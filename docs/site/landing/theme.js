// Follow the OS until the visitor explicitly chooses light or dark.
(() => {
  const key = 'dev.exact.docs:theme';
  const system = window.matchMedia('(prefers-color-scheme: dark)');
  let mode = 'system';
  try {
    const saved = localStorage.getItem(key);
    if (['light', 'dark'].includes(saved)) mode = saved;
  } catch {}
  function effectiveTheme() {
    return mode === 'system' ? (system.matches ? 'dark' : 'light') : mode;
  }
  function apply() {
    const dark = effectiveTheme() === 'dark';
    document.documentElement.dataset.colorMode = mode;
    document.documentElement.dataset.theme = dark ? 'dark' : 'light';
    const button = document.getElementById('theme-toggle');
    if (button) {
      button.setAttribute('aria-checked', String(dark));
      button.title = `Switch to ${dark ? 'light' : 'dark'} mode`;
    }
  }
  apply();
  system.addEventListener('change', () => {
    if (mode === 'system') apply();
  });
  window.addEventListener('storage', (event) => {
    if (event.key === key || event.key === null) {
      mode = ['light', 'dark'].includes(event.newValue) ? event.newValue : 'system';
      apply();
    }
  });
  document.addEventListener('DOMContentLoaded', () => {
    apply();
    document.getElementById('theme-toggle').addEventListener('click', () => {
      mode = effectiveTheme() === 'dark' ? 'light' : 'dark';
      try {
        localStorage.setItem(key, mode);
      } catch {}
      apply();
    });
  });
})();
