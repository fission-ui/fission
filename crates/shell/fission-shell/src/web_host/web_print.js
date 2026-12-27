export function fissionOpenPrintWindow(signal) {
  if (globalThis.navigator?.pdfViewerEnabled === false) {
    const error = new Error("The browser cannot display a PDF for printing.");
    error.name = "unsupported";
    throw error;
  }
  const popup = globalThis.open("about:blank", "_blank");
  if (!popup) {
    const error = new Error("The browser blocked the print window. Allow popups and try again.");
    error.name = "popup_blocked";
    throw error;
  }
  const ticket = { popup, signal, cancel: null };
  ticket.cancel = () => fissionClosePrintWindow(ticket);
  signal.addEventListener("abort", ticket.cancel, { once: true });
  return ticket;
}

export function fissionClosePrintWindow(ticket) {
  const { popup, signal } = ticket;
  signal.removeEventListener("abort", ticket.cancel);
  if (popup && !popup.closed) popup.close();
}

export function fissionShowPdfPrintWindow(ticket, bytes, title) {
  const { popup, signal } = ticket;
  if (signal.aborted || popup.closed) return Promise.resolve("Cancelled");
  const url = URL.createObjectURL(new Blob([bytes], { type: "application/pdf" }));
  return new Promise((resolve, reject) => {
    let settled = false;
    const abort = () => finish("Cancelled");
    const checkClosed = setInterval(() => {
      if (popup.closed) finish("Cancelled");
    }, 100);
    const loadTimeout = setTimeout(() => {
      const error = new Error("The browser did not load the PDF print frame.");
      error.name = "print_load_timeout";
      finish(null, error);
    }, 30000);
    const finish = (outcome, error) => {
      if (settled) return;
      settled = true;
      clearInterval(checkClosed);
      clearTimeout(loadTimeout);
      signal.removeEventListener("abort", abort);
      signal.removeEventListener("abort", ticket.cancel);
      if (error || outcome !== "Presented") {
        URL.revokeObjectURL(url);
        fissionClosePrintWindow(ticket);
      }
      if (error) reject(error); else resolve(outcome);
    };

    signal.addEventListener("abort", abort, { once: true });
    try {
      const document = popup.document;
      document.open();
      document.write(`<!doctype html>
<html>
  <head>
    <meta charset="utf-8">
    <title></title>
    <style>html,body{height:100%;margin:0}iframe{display:block;width:100%;height:100%;border:0}</style>
  </head>
  <body></body>
</html>`);
      document.close();
      document.title = title || "Print PDF";
      popup.addEventListener("unload", () => URL.revokeObjectURL(url), { once: true });

      const frame = document.createElement("iframe");
      frame.title = title ? `PDF to print: ${title}` : "PDF to print";
      frame.addEventListener("error", () => {
        const error = new Error("The browser could not display the PDF for printing.");
        error.name = "print_load_failed";
        finish(null, error);
      }, { once: true });
      frame.addEventListener("load", () => {
        if (settled || signal.aborted || popup.closed) return finish("Cancelled");
        try {
          popup.focus();
          popup.print();
          // Browser print APIs do not report whether the user accepted or
          // cancelled the dialog, so report presentation rather than completion.
          finish("Presented");
        } catch (error) {
          finish(null, error);
        }
      }, { once: true });
      frame.src = url;
      document.body.append(frame);
    } catch (error) {
      finish(null, error);
    }
  });
}
