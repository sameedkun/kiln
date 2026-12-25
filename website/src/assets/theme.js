// Before the page is drawn: the theme chosen here before, or the system's.
{
  let kept = null;
  try { kept = localStorage.getItem("kiln-theme"); } catch { /* storage may be off */ }
  const system = matchMedia("(prefers-color-scheme: dark)");
  const show = () => { document.documentElement.dataset.theme = kept ?? (system.matches ? "dark" : "light"); };
  show();
  system.addEventListener("change", show);
  // Windows' "Transparency effects" off.
  if (matchMedia("(prefers-reduced-transparency: reduce)").matches) document.documentElement.dataset.solid = "";
  window.kilnTheme = (theme) => {
    kept = theme;
    try { localStorage.setItem("kiln-theme", theme); } catch { /* it holds for this page */ }
    show();
  };
}
