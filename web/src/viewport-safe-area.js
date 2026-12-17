function watchSafeAreaBottom(changed) {
  // The host can change this band without resizing the viewport.
  const band = document.createElement("div");
  band.style.cssText = "position:fixed;top:0;left:0;visibility:hidden;contain:strict;width:0;height:env(safe-area-inset-bottom,0px)";
  document.documentElement.append(band);
  const observer = new ResizeObserver(changed);
  observer.observe(band);
  return {
    read: () => band.offsetHeight,
    refresh() {},
    close() {
      observer.disconnect();
      band.remove();
    }
  };
}
