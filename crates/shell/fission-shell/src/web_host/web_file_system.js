// The filesystem feature uses the picker's existing database and stream lifetimes.
import {
  registerHandle, requireActive, scopedFileReader, scopedFileWriter, storedFileSystemHandle,
} from "./web_file_picker.js";

const handles = new Map();

function grantFor(id, signal) {
  requireActive(signal);
  const grant = handles.get(Number(id));
  if (!grant || grant.signal !== signal) {
    throw Object.assign(new Error("the directory handle is no longer active"), { name: "invalid_handle" });
  }
  return grant;
}

function requireHandle(id, signal) {
  return grantFor(id, signal).value;
}

function parts(path) {
  return path ? String(path).split("/") : [];
}

async function directoryAt(root, path, create, signal) {
  let current = root;
  for (const component of parts(path)) {
    requireActive(signal);
    current = await current.getDirectoryHandle(component, { create: Boolean(create) });
  }
  requireActive(signal);
  return current;
}

async function parentAndName(root, path, createParents, signal) {
  const components = parts(path);
  if (components.length === 0) throw Object.assign(new Error("the directory root is not a file entry"), { name: "invalid_path" });
  const name = components.pop();
  return { parent: await directoryAt(root, components.join("/"), createParents, signal), name };
}

function permissionName(value) {
  return value === "granted" || value === "prompt" || value === "denied" ? value : "unknown";
}

async function permission(handle, mode, request) {
  const options = { mode: mode === "readwrite" ? "readwrite" : "read" };
  if (request && handle.requestPermission) return permissionName(await handle.requestPermission(options));
  if (handle.queryPermission) return permissionName(await handle.queryPermission(options));
  return "unknown";
}

async function describeDirectory(handle, mode, signal) {
  requireActive(signal);
  const status = await permission(handle, mode, false);
  return { id: registerHandle(handles, handle, signal), name: handle.name || "selected-folder", permission: status };
}

export async function fissionPickDirectory(mode, persistenceKey, signal) {
  requireActive(signal);
  if (!globalThis.showDirectoryPicker) {
    throw Object.assign(new Error("the File System Access directory picker is unavailable in this browser"), { name: "unsupported" });
  }
  let handle;
  try {
    handle = await globalThis.showDirectoryPicker({ mode: mode === "readwrite" ? "readwrite" : "read" });
  } catch (error) {
    if (error?.name === "AbortError") return null;
    throw error;
  }
  if (persistenceKey) await storedFileSystemHandle(persistenceKey, handle, false, signal);
  return describeDirectory(handle, mode, signal);
}

export async function fissionRestoreDirectory(mode, persistenceKey, signal) {
  const handle = await storedFileSystemHandle(persistenceKey, undefined, false, signal);
  return handle ? describeDirectory(handle, mode, signal) : null;
}

export async function fissionForgetDirectory(persistenceKey, signal) {
  await storedFileSystemHandle(persistenceKey, undefined, true, signal);
}

export function fissionDirectoryPermission(id, mode, request, signal) {
  return permission(requireHandle(id, signal), mode, request);
}

export async function fissionListDirectory(id, path, signal) {
  const directory = await directoryAt(requireHandle(id, signal), path, false, signal);
  const entries = [];
  for await (const [name, handle] of directory.entries()) {
    requireActive(signal);
    const childPath = path ? `${path}/${name}` : name;
    if (handle.kind === "file") {
      const file = await handle.getFile();
      requireActive(signal);
      entries.push({ name, path: childPath, kind: "file", byteLen: file.size, modifiedMillis: file.lastModified });
    } else {
      entries.push({ name, path: childPath, kind: "directory", byteLen: null, modifiedMillis: null });
    }
  }
  entries.sort((left, right) => left.name.localeCompare(right.name));
  return entries;
}

export async function fissionStatEntry(id, path, signal) {
  const root = requireHandle(id, signal);
  if (!path) return { name: root.name || "selected-folder", path: "", kind: "directory", byteLen: null, modifiedMillis: null };
  const { parent, name } = await parentAndName(root, path, false, signal);
  requireActive(signal);
  try {
    const handle = await parent.getFileHandle(name);
    requireActive(signal);
    const file = await handle.getFile();
    requireActive(signal);
    return { name, path, kind: "file", byteLen: file.size, modifiedMillis: file.lastModified };
  } catch (error) {
    requireActive(signal);
    try {
      await parent.getDirectoryHandle(name);
      return { name, path, kind: "directory", byteLen: null, modifiedMillis: null };
    } catch (_) {}
    throw error;
  }
}

export async function fissionReadFile(id, path, signal) {
  const { parent, name } = await parentAndName(requireHandle(id, signal), path, false, signal);
  requireActive(signal);
  const handle = await parent.getFileHandle(name);
  requireActive(signal);
  const file = await handle.getFile();
  requireActive(signal);
  return { reader: scopedFileReader(file.stream().getReader(), signal), byteLen: file.size, modifiedMillis: file.lastModified };
}

export function fissionReadFileChunk(reader) {
  return reader.read();
}

export function fissionCancelFileReader(reader) {
  return reader.cancel().catch(() => undefined);
}

export async function fissionOpenFileWriter(id, path, createParents, overwrite, signal) {
  const { parent, name } = await parentAndName(requireHandle(id, signal), path, createParents, signal);
  requireActive(signal);
  if (!overwrite) {
    try {
      await parent.getFileHandle(name);
      throw Object.assign(new Error("the file already exists"), { name: "already_exists" });
    } catch (error) {
      if (!error || error.name !== "NotFoundError") throw error;
    }
  }
  requireActive(signal);
  const file = await parent.getFileHandle(name, { create: true });
  return scopedFileWriter(file, signal);
}

export function fissionWriteFileChunk(writable, bytes) {
  return writable.write(bytes);
}

export function fissionCloseFileWriter(writable) {
  return writable.close();
}

export function fissionAbortFileWriter(writable) {
  return writable.abort().catch(() => undefined);
}

export async function fissionCreateDirectory(id, path, recursive, signal) {
  const root = requireHandle(id, signal);
  if (!path) return;
  if (recursive) return void await directoryAt(root, path, true, signal);
  const { parent, name } = await parentAndName(root, path, false, signal);
  requireActive(signal);
  await parent.getDirectoryHandle(name, { create: true });
}

export async function fissionRemoveEntry(id, path, recursive, signal) {
  const { parent, name } = await parentAndName(requireHandle(id, signal), path, false, signal);
  requireActive(signal);
  await parent.removeEntry(name, { recursive: Boolean(recursive) });
}

export async function fissionReleaseDirectory(id, signal) {
  grantFor(id, signal).release();
}
