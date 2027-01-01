(function () {
  var input = document.getElementById("da-nav-filter");
  if (!input) return;
  var apiLoaded = false;
  function siteRoot() {
    var link = document.querySelector("link[href*='_docatlas/style.css']");
    if (!link) return "";
    var href = link.getAttribute("href") || "";
    var idx = href.indexOf("_docatlas/");
    return idx >= 0 ? href.slice(0, idx) : "";
  }
  function ensureApiNav(cb) {
    if (apiLoaded) {
      cb();
      return;
    }
    var root = siteRoot();
    var s = document.createElement("script");
    s.src = root + "_docatlas/nav-data.js";
    s.onload = function () {
      apiLoaded = true;
      cb();
    };
    document.body.appendChild(s);
  }
  function injectApiMatches(q, list) {
    if (!q) return;
    var navKey = (document.body.getAttribute("data-da-nav-api") || "nav-api");
    var data = window.docatlas && docatlas._cache && docatlas._cache[navKey];
    if (!data || !data.length) return;
    var ul = list.querySelector(".da-nav-api-filter");
    if (!ul) {
      ul = document.createElement("ul");
      ul.className = "da-nav-list da-nav-api-filter";
      list.appendChild(ul);
    }
    ul.innerHTML = "";
    data.forEach(function (row) {
      if (row.title.toLowerCase().indexOf(q) === -1) return;
      var li = document.createElement("li");
      li.className = "da-nav-item";
      var a = document.createElement("a");
      a.href = siteRoot() + row.href;
      a.textContent = row.title;
      li.appendChild(a);
      ul.appendChild(li);
    });
    ul.style.display = ul.childNodes.length ? "" : "none";
  }
  input.addEventListener("input", function () {
    var q = input.value.trim().toLowerCase();
    document.querySelectorAll(".da-nav-item").forEach(function (li) {
      if (li.closest(".da-nav-api-filter")) return;
      var t = (li.textContent || "").toLowerCase();
      li.style.display = !q || t.indexOf(q) !== -1 ? "" : "none";
    });
    if (q) {
      document.querySelectorAll(".da-nav-group").forEach(function (d) {
        d.open = true;
      });
      ensureApiNav(function () {
        document.querySelectorAll(".da-nav-list").forEach(function (list) {
          injectApiMatches(q, list.closest("details").querySelector(".da-nav-list") || list);
        });
        var apiGroup = document.querySelector('.da-nav-group[data-section="api"] .da-nav-list');
        if (apiGroup) injectApiMatches(q, apiGroup);
      });
    } else {
      document.querySelectorAll(".da-nav-api-filter").forEach(function (ul) {
        ul.innerHTML = "";
        ul.style.display = "none";
      });
    }
  });
})();