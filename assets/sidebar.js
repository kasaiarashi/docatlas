// Draws the sidebar of `[site] sidebar = "lazy"` from sidebar-data.js, as a full page has it.
(function () {
  var aside = document.querySelector(".da-sidebar");
  var groups = window.docatlasSidebar;
  if (!aside || !groups) return;
  var root = aside.getAttribute("data-root") || "";
  var current = aside.getAttribute("data-current") || "";
  var section = aside.getAttribute("data-section") || "";
  var here = decodeURI(current).replace(/\.html$/, "");

  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }
  function link(address, title) {
    var a = el("a", "", title);
    a.href = root + address;
    if (address === current) a.setAttribute("aria-current", "page");
    return a;
  }
  function has(item) {
    return item[0] === current || (item[2] || []).some(has);
  }
  function add(list, item) {
    var active = item[0] === current ? " da-nav-item-active" : "";
    if (item[3]) {
      var li = el("li", "da-nav-module" + active);
      var details = el("details");
      var summary = el("summary");
      var nested = el("ul", "da-nav-nested");
      details.open = has(item);
      summary.appendChild(link(item[0], item[1]));
      details.appendChild(summary);
      details.appendChild(nested);
      li.appendChild(details);
      list.appendChild(li);
      // The symbols of the other modules stay out, as in a full page.
      if (details.open) item[2].forEach(function (c) { add(nested, c); });
      return;
    }
    var row = el("li", "da-nav-item" + active);
    row.appendChild(link(item[0], item[1]));
    list.appendChild(row);
    (item[2] || []).forEach(function (c) { add(list, c); });
  }
  function sectionOf(folder) {
    if (folder && (here === folder || here.indexOf(folder + "/") === 0)) return folder;
    return here.split("/")[0];
  }

  var nav = el("nav", "da-sidebar-nav");
  nav.setAttribute("aria-label", "Documentation");
  var label = el("label", "da-sidebar-filter");
  label.appendChild(el("span", "da-sr-only", "Filter"));
  var input = el("input");
  input.type = "search";
  input.id = "da-nav-filter";
  input.placeholder = "Filter";
  input.autocomplete = "off";
  label.appendChild(input);
  nav.appendChild(label);
  groups.forEach(function (g) {
    var details = el("details", "da-nav-group");
    details.setAttribute("data-section", g.folder);
    details.setAttribute("data-collapsed", g.collapsed);
    details.open = sectionOf(g.folder) === section || (!g.folder && !section);
    var summary = el("summary");
    summary.appendChild(el("span", "da-nav-group-title", g.title));
    var list = el("ul", "da-nav-list");
    if (g.head) add(list, g.head);
    g.items.forEach(function (item) { add(list, item); });
    details.appendChild(summary);
    details.appendChild(list);
    nav.appendChild(details);
  });
  aside.textContent = "";
  aside.appendChild(nav);
})();
