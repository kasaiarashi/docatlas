(function () {
  var key = "docatlas-theme";
  var stored = localStorage.getItem(key);
  var dark = stored
    ? stored === "dark"
    : window.matchMedia("(prefers-color-scheme: dark)").matches;
  document.documentElement.setAttribute("data-theme", dark ? "dark" : "light");
  window.__docatlasThemeKey = key;
})();