async function start() {
  // On phones the index only shows the app list. Some browsers still load
  // hidden, lazy frames: wait for a visible preview before loading WebAssembly.
  if (window.parent !== window && "IntersectionObserver" in window) {
    await new Promise(resolve => {
      const observer = new IntersectionObserver(([entry]) => {
        if (!entry.isIntersecting || !entry.intersectionRect.width || !entry.intersectionRect.height) return;
        observer.disconnect();
        resolve();
      }, { threshold: 0.001 });
      observer.observe(document.documentElement);
    });
  }
  const { default: init, mount } = await import("./pkg/example_showcase.js");
  const slug = new URL(location.href).searchParams.get("example") || "todo-design-system";
  if (slug === "store-sqlite") {
    if (!crossOriginIsolated) {
      throw new Error("Projects needs cross-origin isolation for SQLite. Open this site with COOP and COEP enabled, or run the desktop example locally.");
    }
    const { installFissionSqlite } = await import("./sqlite/fission-sqlite.mjs");
    // This is the existing browser storage namespace, not a path to the site.
    installFissionSqlite({ appId: "rs.fission.docs2.showcase.projects" });
  }
  await init();
  mount(slug);
  // WebApp appends the canvas to its mount. A covered live region would
  // still announce "Loading" to assistive technology and animate forever.
  document.querySelector(".showcase-loader")?.remove();
}

try {
  await start();
} catch (error) {
  const host = document.getElementById("fission-web-mount");
  host.replaceChildren();
  host.setAttribute("role", "alert");
  host.classList.add("showcase-error");
  host.textContent = String(error);
  console.error(error);
}
