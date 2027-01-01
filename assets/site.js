(function () {
  window.docatlas = window.docatlas || {
    _cache: {},
    _pending: {},
    load: function (name, data) {
      this._cache[name] = data;
    },
  };
  function toggleTheme() {
    var html = document.documentElement;
    var next = html.getAttribute("data-theme") === "dark" ? "light" : "dark";
    html.setAttribute("data-theme", next);
    try { localStorage.setItem(window.__docatlasThemeKey || "docatlas-theme", next === "dark" ? "dark" : "light"); } catch (e) {}
  }
  var tb = document.getElementById("da-theme-toggle");
  if (tb) tb.addEventListener("click", toggleTheme);
  document.querySelectorAll("pre.da-code").forEach(function (pre) {
    var btn = document.createElement("button");
    btn.type = "button";
    btn.className = "da-copy";
    btn.textContent = "Copy";
    btn.addEventListener("click", function () {
      var code = pre.querySelector("code");
      if (code) navigator.clipboard.writeText(code.textContent || "");
    });
    pre.appendChild(btn);
  });
  var menu = document.getElementById("da-menu-btn");
  var layout = document.querySelector(".da-layout");
  if (menu && layout) {
    function setMenuOpen(open) {
      layout.classList.toggle("da-sidebar-open", open);
      menu.setAttribute("aria-expanded", open ? "true" : "false");
    }
    menu.addEventListener("click", function () {
      setMenuOpen(!layout.classList.contains("da-sidebar-open"));
    });
    document.addEventListener("keydown", function (e) {
      if (e.key === "Escape" && layout.classList.contains("da-sidebar-open")) {
        var dlg = document.getElementById("da-search-dlg");
        if (dlg && !dlg.hidden) return;
        setMenuOpen(false);
        menu.focus();
      }
    });
    document.addEventListener("click", function (e) {
      if (!layout.classList.contains("da-sidebar-open")) return;
      var sb = document.querySelector(".da-sidebar");
      if (menu.contains(e.target) || (sb && sb.contains(e.target))) return;
      setMenuOpen(false);
    });
  }
  var toc = document.querySelector(".da-toc");
  if (toc && "IntersectionObserver" in window) {
    var links = toc.querySelectorAll("a[href^='#']");
    var map = {};
    links.forEach(function (a) {
      var id = a.getAttribute("href").slice(1);
      var el = document.getElementById(id);
      if (el) map[id] = { link: a, el: el };
    });
    var obs = new IntersectionObserver(
      function (ents) {
        ents.forEach(function (en) {
          if (en.isIntersecting) {
            links.forEach(function (l) { l.classList.remove("da-toc-active"); });
            var m = map[en.target.id];
            if (m) m.link.classList.add("da-toc-active");
          }
        });
      },
      { rootMargin: "-20% 0px -70% 0px", threshold: 0 }
    );
    Object.keys(map).forEach(function (k) { obs.observe(map[k].el); });
  }
  document.addEventListener("keydown", function (e) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
      e.preventDefault();
      var s = document.getElementById("da-search-open");
      if (s) s.click();
    }
  });
})();