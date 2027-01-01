(function () {
  var cur = document.body.getAttribute("data-da-version");
  if (!cur) return;

  function siteRoot() {
    var link = document.querySelector("link[href*='_docatlas/style.css']");
    if (!link) return "";
    var href = link.getAttribute("href") || "";
    var idx = href.indexOf("_docatlas/");
    return idx >= 0 ? href.slice(0, idx) : "";
  }

  function pageHref() {
    return document.body.getAttribute("data-da-page-href") || "index.html";
  }

  function ensurePages(ver, cb) {
    var key = "pages-" + ver;
    if (window.docatlas && docatlas._cache && docatlas._cache[key]) {
      cb(docatlas._cache[key]);
      return;
    }
    var s = document.createElement("script");
    s.src = siteRoot() + "../" + ver + "/_docatlas/pages.js";
    s.onload = function () {
      cb((window.docatlas && docatlas._cache && docatlas._cache[key]) || null);
    };
    s.onerror = function () {
      cb(null);
    };
    document.body.appendChild(s);
  }

  function startHref(ver, home) {
    var tail = (home || "index") + ".html";
    return siteRoot() + "../" + ver + "/" + tail;
  }

  var sel = null;

  function showCurrent() {
    if (sel) sel.value = cur;
  }

  // The select shows the version of this page again, also after Back.
  function go(href) {
    showCurrent();
    location.href = href;
  }

  function switchTo(ver) {
    var rel = pageHref();
    if (!rel || rel === "index.html") {
      go(startHref(ver, "index"));
      return;
    }
    ensurePages(ver, function (data) {
      var ids = (data && data.ids) || [];
      var home = (data && data.home) || "index";
      var id = document.body.getAttribute("data-da-page-id") || "";
      var hit = id && ids.indexOf(id) !== -1;
      go(hit ? siteRoot() + "../" + ver + "/" + rel : startHref(ver, home));
    });
  }

  function init(manifest) {
    if (!manifest || !manifest.list || manifest.list.length === 0) return;
    var label = document.getElementById("da-version-label");
    if (!label) return;
    sel = document.createElement("select");
    sel.id = "da-version-select";
    sel.className = "da-version-select";
    sel.setAttribute("aria-label", "Documentation version");
    manifest.list.forEach(function (v) {
      var o = document.createElement("option");
      o.value = v;
      o.textContent = v;
      if (v === cur) o.selected = true;
      sel.appendChild(o);
    });
    label.replaceWith(sel);
    showCurrent();
    window.addEventListener("pageshow", showCurrent);
    sel.addEventListener("change", function () {
      if (sel.value && sel.value !== cur) switchTo(sel.value);
    });

    if (cur !== manifest.latest) {
      var bar = document.getElementById("da-version-outdated");
      if (bar) {
        var a = bar.querySelector("a");
        if (a) {
          a.href = siteRoot() + "../" + manifest.latest + "/index.html";
        }
        bar.hidden = false;
      }
    }
  }

  function boot() {
    var manifest = window.docatlas && docatlas._cache && docatlas._cache.versions;
    if (manifest) {
      init(manifest);
      return;
    }
    var root = siteRoot();
    var s = document.createElement("script");
    s.src = root + "../versions.js";
    s.onload = function () {
      init((window.docatlas && docatlas._cache && docatlas._cache.versions) || null);
    };
    document.body.appendChild(s);
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", boot);
  } else {
    boot();
  }
})();