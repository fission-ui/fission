const pickedFiles = new Map();
const writableFiles = new Map();
let nextPickedFile = 1;
const fallbackFileChunkSize = 256 * 1024;
const maxFileChunkSize = 16 * 1024 * 1024;
const savedFileKeyNamespace = "fission.save-file";
const openFileKeyNamespace = "fission.open-file";

function permissionName(value) {
  return value === "granted" || value === "prompt" || value === "denied" ? value : "unknown";
}

async function permission(handle, request) {
  const options = { mode: "readwrite" };
  if (request && handle.requestPermission) return permissionName(await handle.requestPermission(options));
  if (handle.queryPermission) return permissionName(await handle.queryPermission(options));
  return "unknown";
}

function requireSaveFileKey(key) {
  const normalized = String(key || "").trim();
  if (!normalized) throw Object.assign(new Error("save-file persistence keys cannot be empty"), { name: "invalid_persistence_key" });
  // IndexedDB compound keys cannot collide with the directory API's legacy
  // string keys, even if an app chooses the same visible persistence key.
  return [savedFileKeyNamespace, normalized];
}

function openFileKey(token) {
  const normalized = String(token || "");
  if (!/^web-file:v1:[0-9a-f]{32}$/.test(normalized)) {
    throw Object.assign(new Error("the persistent file reference is malformed"), { name: "invalid_reference" });
  }
  return [openFileKeyNamespace, normalized];
}

function openHandleDatabase() {
    if (!globalThis.indexedDB) throw Object.assign(new Error("IndexedDB is unavailable, so file handles cannot be persisted"), { name: "unsupported" });
  return new Promise((resolve, reject) => {
    const request = indexedDB.open("fission-file-system-handles", 1);
    request.onupgradeneeded = () => {
      if (!request.result.objectStoreNames.contains("handles")) request.result.createObjectStore("handles");
    };
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error || new Error("failed to open the file handle database"));
  });
}

export async function storedFileSystemHandle(key, value, remove, signal) {
  requireActive(signal);
  const database = await openHandleDatabase();
  let transaction;
  const cancel = () => {
    // Committed transactions cannot be rolled back.
    try { transaction.abort(); } catch {}
  };
  try {
    requireActive(signal);
    return await new Promise((resolve, reject) => {
      transaction = database.transaction("handles", remove || value !== undefined ? "readwrite" : "readonly");
      signal?.addEventListener("abort", cancel, { once: true });
      const store = transaction.objectStore("handles");
      const request = remove ? store.delete(key) : (value !== undefined ? store.put(value, key) : store.get(key));
      let result;
      request.onsuccess = () => { result = request.result; };
      request.onerror = () => reject(request.error || new Error("file handle persistence failed"));
      transaction.oncomplete = () => resolve(result);
      transaction.onerror = () => reject(transaction.error || new Error("file handle transaction failed"));
      transaction.onabort = () => reject(transaction.error || new Error("file handle transaction was aborted"));
    });
  } finally {
    signal?.removeEventListener("abort", cancel);
    database.close();
  }
}

export function requireActive(signal) {
  if (signal?.aborted) throw new DOMException("the file host was removed", "AbortError");
}

export function registerHandle(handles, value, signal) {
  requireActive(signal);
  const id = nextPickedFile;
  nextPickedFile = id >= 0xffffffff ? 1 : id + 1;
  if (handles.has(id)) throw Object.assign(new Error("too many file handles are active"), { name: "resource_exhausted" });
  const release = () => {
    signal?.removeEventListener("abort", release);
    handles.delete(id);
  };
  handles.set(id, { value, signal, release });
  signal?.addEventListener("abort", release, { once: true });
  return id;
}

function writableHandle(fileId, signal) {
  const grant = writableFiles.get(Number(fileId));
  if (!grant || grant.signal !== signal) {
    throw Object.assign(new Error("the selected browser save destination is no longer active"), { name: "invalid_handle" });
  }
  return grant.value;
}

// A drop is available only on its own mount, during synchronous dispatch.
// Register the File objects, not their contents, in this Wasm module's picker.
export function fissionTakeDroppedFiles(mountId) {
  // Match the SSR bridge's mount lookup, including its precedence when both exist.
  const mount = document.getElementById(mountId)
    || document.querySelector('[data-fission-semantics="' + CSS.escape(mountId) + '"]');
  const key = Symbol.for("fission.island.dropped-files");
  if (!mount?.[key]) return [];
  const { files, signal } = mount[key];
  delete mount[key];
  const selected = [];
  try {
    for (const file of files) {
      selected.push({ name: file.name, contentType: file.type || null,
        byteLen: file.size, fileId: registerHandle(pickedFiles, file, signal) });
    }
    return selected;
  } catch (error) {
    for (const file of selected) fissionReleasePickedFile(file.fileId);
    throw error;
  }
}

function persistentReferenceToken() {
  if (!globalThis.crypto || typeof globalThis.crypto.getRandomValues !== "function") {
    throw Object.assign(new Error("secure random tokens are unavailable in this browser"), { name: "unsupported" });
  }
  const bytes = new Uint8Array(16);
  globalThis.crypto.getRandomValues(bytes);
  return "web-file:v1:" + Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
}

function referenceUnavailable(code, message) {
  return { status: "unavailable", code, message };
}

function canRetainPickedFiles() {
  if (typeof globalThis.showOpenFilePicker !== "function") return false;
  // Cross-origin embedded apps can still use a normal file input. The File
  // System Access picker is available only in the top-level origin.
  try {
    return globalThis.top == null || globalThis.top.location.origin === globalThis.location.origin;
  } catch {
    return false;
  }
}

export async function fissionPickOpenFiles(allowMultiple, accept, serializedTypes, retainReference, signal) {
  requireActive(signal);
  if (retainReference && canRetainPickedFiles()) {
    let handles;
    try {
      const options = { multiple: Boolean(allowMultiple) };
      const types = JSON.parse(serializedTypes);
      if (types.length > 0) {
        options.types = types.map(([description, accept]) => ({ description, accept }));
      }
      handles = await globalThis.showOpenFilePicker(options);
    } catch (error) {
      if (error && error.name === "AbortError") return [];
      throw error;
    }
    if (signal?.aborted) return [];
    const selectedFiles = [];
    try {
      for (const handle of handles) {
        const file = await handle.getFile();
        if (signal?.aborted) return [];
        selectedFiles.push({ handle, file, fileId: registerHandle(pickedFiles, file, signal) });
      }
    } catch (error) {
      for (const selected of selectedFiles) fissionReleasePickedFile(selected.fileId);
      throw error;
    }

    const selected = [];
    for (const { handle, file, fileId } of selectedFiles) {
      if (signal?.aborted) break;
      let persistentReference;
      try {
        const token = persistentReferenceToken();
        await storedFileSystemHandle(openFileKey(token), handle, false, signal);
        persistentReference = { status: "available", token };
      } catch (error) {
        persistentReference = referenceUnavailable(
          error && error.name ? String(error.name).toLowerCase() : "reference_unavailable",
          error && error.message ? error.message : "the browser could not retain this file reference",
        );
      }
      selected.push({
        name: file.name || "selected-file",
        contentType: file.type || null,
        byteLen: file.size,
        fileId,
        persistentReference,
      });
    }
    if (signal?.aborted) {
      for (const item of selected) {
        if (item.persistentReference.token) await fissionForgetPersistentFile(item.persistentReference.token);
      }
      return [];
    }
    return selected;
  }

  return new Promise((resolve, reject) => {
    const input = document.createElement("input");
    input.type = "file";
    input.multiple = Boolean(allowMultiple);
    if (accept) input.accept = accept;
    input.style.position = "fixed";
    input.style.left = "-10000px";
    input.style.width = "1px";
    input.style.height = "1px";
    document.body.appendChild(input);

    let settled = false;
    const cancel = () => finish([]);
    const finish = (value, error) => {
      if (settled) return;
      settled = true;
      input.onchange = input.oncancel = null;
      signal?.removeEventListener("abort", cancel);
      input.remove();
      if (error) reject(error); else resolve(value);
    };
    signal?.addEventListener("abort", cancel, { once: true });
    input.oncancel = cancel;
    input.onchange = () => {
      if (settled) return;
      const selected = [];
      try {
        for (const file of Array.from(input.files || [])) {
          selected.push({
            name: file.name || "selected-file",
            contentType: file.type || null,
            byteLen: file.size,
            fileId: registerHandle(pickedFiles, file, signal),
            persistentReference: retainReference
              ? referenceUnavailable(
                  "unsupported",
                "persistent file selection is unavailable in this browser context",
                )
              : { status: "not_requested" },
          });
        }
        finish(selected);
      } catch (error) {
        for (const file of selected) fissionReleasePickedFile(file.fileId);
        finish(null, error);
      }
    };
    try { input.click(); } catch (error) { finish(null, error); }
  });
}

export async function fissionOpenPersistentFile(token, signal) {
  const key = openFileKey(token);
  let handle;
  try {
    handle = await storedFileSystemHandle(key, undefined, false, signal);
  } catch (error) {
    throw Object.assign(
      new Error(error && error.message ? error.message : "the stored file reference could not be read"),
      { name: "reference_unavailable" },
    );
  }
  if (!handle) {
    throw Object.assign(new Error("the browser no longer has this persisted file reference"), {
      name: "stale_reference",
    });
  }
  if (handle.queryPermission) {
    let permission;
    try {
      permission = await handle.queryPermission({ mode: "read" });
      if (!signal?.aborted && permission === "prompt" && handle.requestPermission) {
        permission = await handle.requestPermission({ mode: "read" });
      }
    } catch (error) {
      throw Object.assign(
        new Error(error && error.message ? error.message : "browser permission to read this file was denied"),
        { name: "permission_denied" },
      );
    }
    if (permission !== "granted") {
      throw Object.assign(new Error("browser permission to read this file was denied"), {
        name: "permission_denied",
      });
    }
  }
  requireActive(signal);
  let file;
  try {
    file = await handle.getFile();
  } catch (error) {
    const name = error && ["NotAllowedError", "SecurityError"].includes(error.name)
      ? "permission_denied"
      : (error && error.name === "NotFoundError" ? "stale_reference" : "open_failed");
    throw Object.assign(
      new Error(error && error.message ? error.message : "the referenced file could not be reopened"),
      { name },
    );
  }
  return {
    name: file.name || "selected-file",
    contentType: file.type || null,
    byteLen: file.size,
    fileId: registerHandle(pickedFiles, file, signal),
  };
}

export async function fissionForgetPersistentFile(token, signal) {
  await storedFileSystemHandle(openFileKey(token), undefined, true, signal);
}

export function fissionOpenPickedFileReader(fileId, preferredChunkBytes) {
  const id = Number(fileId);
  const grant = pickedFiles.get(id);
  const file = grant?.value;
  if (!file) throw Object.assign(new Error("the selected browser file is no longer available"), { name: "invalid_handle" });
  grant.release();
  const reader = openReader(file, preferredChunkBytes);
  return scopedFileReader(reader, grant.signal);
}

export function scopedFileReader(reader, signal) {
  const cancel = () => reader.cancel().catch(() => undefined);
  signal?.addEventListener("abort", cancel, { once: true });
  return {
    async read() {
      requireActive(signal);
      try {
        const result = await reader.read();
        requireActive(signal);
        if (result.done) signal?.removeEventListener("abort", cancel);
        return result;
      } catch (error) {
        signal?.removeEventListener("abort", cancel);
        throw error;
      }
    },
    cancel() {
      signal?.removeEventListener("abort", cancel);
      return signal?.aborted ? Promise.resolve() : reader.cancel();
    },
  };
}

function openReader(file, preferredChunkBytes) {

  const requestedChunkSize = Number(preferredChunkBytes);
  if (!(Number.isSafeInteger(requestedChunkSize) && requestedChunkSize > 0) && typeof file.stream === "function") {
    const reader = file.stream().getReader();
    let pending = null;
    let offset = 0;
    return {
      async read() {
        while (!pending || offset >= pending.byteLength) {
          const result = await reader.read();
          if (result.done) return { done: true, value: undefined };
          pending = result.value instanceof Uint8Array ? result.value : new Uint8Array(result.value);
          offset = 0;
          if (pending.byteLength === 0) continue;
        }
        const end = Math.min(offset + maxFileChunkSize, pending.byteLength);
        const value = pending.subarray(offset, end);
        offset = end;
        return { done: false, value };
      },
      cancel() { return reader.cancel().catch(() => undefined); },
    };
  }

  const chunkSize = Number.isSafeInteger(requestedChunkSize) && requestedChunkSize > 0
    ? Math.min(requestedChunkSize, maxFileChunkSize)
    : fallbackFileChunkSize;
  let offset = 0;
  let cancelled = false;
  return {
    async read() {
      if (cancelled || offset >= file.size) return { done: true, value: undefined };
      const end = Math.min(offset + chunkSize, file.size);
      const value = new Uint8Array(await file.slice(offset, end).arrayBuffer());
      offset = end;
      return { done: false, value };
    },
    async cancel() { cancelled = true; },
  };
}

export function fissionReadPickedFileChunk(reader) {
  return reader.read();
}

export function fissionCancelPickedFileReader(reader) {
  return reader.cancel().catch(() => undefined);
}

export function fissionReleasePickedFile(fileId) {
  pickedFiles.get(Number(fileId))?.release();
}

export function fissionPickSaveFile(suggestedName, serializedTypes, persistenceKey = "", signal) {
  return (async () => {
    requireActive(signal);
    if (!("showSaveFilePicker" in globalThis)) {
      throw Object.assign(new Error("the browser save-file picker is unavailable"), { name: "unsupported" });
    }
    const types = JSON.parse(serializedTypes);
    const options = { suggestedName: suggestedName || "download" };
    if (types.length > 0) {
      options.types = types.map(([description, accept]) => ({ description, accept }));
    }
    let handle;
    try {
      handle = await globalThis.showSaveFilePicker(options);
    } catch (error) {
      if (error && error.name === "AbortError") return null;
      throw error;
    }
    requireActive(signal);
    const filePermission = await permission(handle, false);
    requireActive(signal);
    if (persistenceKey) await storedFileSystemHandle(requireSaveFileKey(persistenceKey), handle, false, signal);
    const id = registerHandle(writableFiles, handle, signal);
    return { id, name: handle.name || options.suggestedName, permission: filePermission };
  })();
}

export async function fissionRestoreSaveFile(persistenceKey, signal) {
  const key = requireSaveFileKey(persistenceKey);
  const handle = await storedFileSystemHandle(key, undefined, false, signal);
  if (!handle) return null;
  const filePermission = await permission(handle, false);
  const id = registerHandle(writableFiles, handle, signal);
  return { id, name: handle.name || "selected-file", permission: filePermission };
}

export async function fissionForgetSaveFile(persistenceKey, signal) {
  await storedFileSystemHandle(requireSaveFileKey(persistenceKey), undefined, true, signal);
}

export function fissionReleaseWritableFile(fileId, signal) {
  const grant = writableFiles.get(Number(fileId));
  if (grant?.signal === signal) grant?.release();
}

export async function fissionWritableFilePermission(fileId, request = false, signal) {
  const handle = writableHandle(fileId, signal);
  return permission(handle, Boolean(request));
}

export async function fissionOpenPickedFileWriter(fileId, signal) {
  const handle = writableHandle(fileId, signal);
  return scopedFileWriter(handle, signal);
}

export async function scopedFileWriter(handle, signal) {
  requireActive(signal);
  const writer = await handle.createWritable();
  const cancel = () => writer.abort().catch(() => undefined);
  if (signal?.aborted) {
    await cancel();
    requireActive(signal);
  }
  signal?.addEventListener("abort", cancel, { once: true });
  return {
    write(bytes) { requireActive(signal); return writer.write(bytes); },
    async close() {
      requireActive(signal);
      await writer.close();
      signal?.removeEventListener("abort", cancel);
    },
    abort() {
      signal?.removeEventListener("abort", cancel);
      return signal?.aborted ? Promise.resolve() : writer.abort();
    },
  };
}

export async function fissionReadSavedFile(fileId, signal) {
  const handle = writableHandle(fileId, signal);
  if (!handle.getFile) throw Object.assign(new Error("this destination cannot be read"), { name: "unsupported" });
  const file = await handle.getFile();
  return { fileId: registerHandle(pickedFiles, file, signal), byteLen: file.size };
}

export function fissionWritePickedFileChunk(writable, bytes) {
  return writable.write(bytes);
}

export function fissionClosePickedFileWriter(writable) {
  return writable.close();
}

export function fissionAbortPickedFileWriter(writable) {
  return writable.abort();
}
