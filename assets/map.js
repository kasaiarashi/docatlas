/* Dependency map. Contract: docs/design/site.md, "Dependency map".
   rebuild() makes the elements for a view, group or filter. Drag, zoom, arrows and focus only
   change attributes, so that the focused or dragged element stays in the page. */
(function () {
  "use strict";

  var SVG_NS = "http://www.w3.org/2000/svg";
  var MAX_ZOOM = 4;
  var DRAG_START = 4;
  var ARROW_STEP = 12;
  var NODE_RADIUS = 10;
  var VIEWS = [
    { id: "documents", nodes: ["doc"], edges: ["link"] },
    { id: "includes", nodes: ["file", "namespace"], edges: ["import"] },
    {
      id: "documents-and-code",
      nodes: ["doc", "file", "namespace", "symbol"],
      edges: ["link", "mentions", "import", "declared"],
    },
    { id: "coverage", nodes: ["file", "namespace"], edges: [] },
  ];
  // One shape for each type, around 0,0. Colour is never the only sign.
  var SHAPES = {
    doc: "M-10,0A10,10 0 1,0 10,0A10,10 0 1,0 -10,0Z",
    file: "M-9,-9H9V9H-9Z",
    namespace: "M-11,0L-5.5,-9.5H5.5L11,0L5.5,9.5H-5.5Z",
    symbol: "M0,-12L11,8H-11Z",
  };
  var NODE_NAMES = { doc: "Document", file: "File", namespace: "Namespace", symbol: "Symbol" };
  var EDGE_NAMES = { link: "Link", mentions: "Mentions", import: "Import", declared: "Declared in" };

  var data = window.docatlas && window.docatlas._cache && window.docatlas._cache.map;
  if (!data || !data.nodes || !data.edges) return;

  var stage = document.getElementById("da-map-stage");
  var svg = document.getElementById("da-map-svg");
  var coverageEl = document.getElementById("da-map-coverage");
  if (!stage || !svg) return;
  var searchEl = document.getElementById("da-map-search");
  var backBtn = document.getElementById("da-map-back");
  var statusEl = document.getElementById("da-map-status");
  var legendEl = document.getElementById("da-map-legend");
  var modulePrefix = stage.getAttribute("data-module-prefix") || "";
  var nodeLimit = parseInt(stage.getAttribute("data-node-limit"), 10) || 300;

  var view = VIEWS[0];
  var openGroup = null; // The name of the open group; "" is a name too.
  var size = { width: 0, height: 0 };
  var transform = { x: 0, y: 0, k: 1 };
  var minZoom = 0.3;
  var nodes = [];
  var links = [];
  var rootEl = null;
  var namesEl = null; // All names, above all shapes.
  var focused = null;
  var gesture = null;
  var blockClick = false;

  function svgEl(name, attrs, parent) {
    var el = document.createElementNS(SVG_NS, name);
    for (var key in attrs) el.setAttribute(key, String(attrs[key]));
    if (parent) parent.appendChild(el);
    return el;
  }

  function shorten(text, max) {
    var chars = Array.from(text);
    return chars.length > max ? chars.slice(0, max - 1).join("") + "…" : text;
  }

  // The same characters stay as in `encode_segment` of src/site/paths.rs.
  function encodePath(path) {
    return path
      .split("/")
      .map(function (seg) {
        return encodeURIComponent(seg).replace(/[!'()*]/g, function (c) {
          return "%" + c.charCodeAt(0).toString(16).toUpperCase();
        });
      })
      .join("/");
  }

  function nodeUrl(node) {
    if (node.type === "doc" || node.type === "symbol") return "../" + encodePath(node.id) + ".html";
    return modulePrefix + encodePath(node.group || "") + ".html";
  }

  // ---- What to show ----

  function select() {
    var query = searchEl ? searchEl.value.trim().toLowerCase() : "";
    var found = [];
    data.nodes.forEach(function (n, i) {
      if (view.nodes.indexOf(n.type) < 0) return;
      if (openGroup !== null && (n.group || "") !== openGroup) return;
      if (
        query &&
        n.title.toLowerCase().indexOf(query) < 0 &&
        n.id.toLowerCase().indexOf(query) < 0 &&
        (n.group || "").toLowerCase().indexOf(query) < 0
      ) {
        return;
      }
      found.push(i);
    });
    var grouped = openGroup === null && found.length > nodeLimit;
    var items = grouped ? groupsOf(found) : found.map(function (i) {
      var n = data.nodes[i];
      return { index: i, type: n.type, title: n.title, url: nodeUrl(n), r: NODE_RADIUS };
    });
    var shown = items.slice(0, nodeLimit);
    return {
      grouped: grouped,
      nodes: shown,
      links: grouped ? [] : linksOf(shown),
      matches: found.length,
      total: items.length,
    };
  }

  function groupsOf(found) {
    var byName = Object.create(null);
    found.forEach(function (i) {
      var name = data.nodes[i].group || "";
      byName[name] = (byName[name] || 0) + 1;
    });
    return Object.keys(byName)
      .sort()
      .map(function (name) {
        var count = byName[name];
        return {
          type: "group",
          group: name,
          title: name || "(no group)",
          count: count,
          r: Math.min(44, 16 + Math.sqrt(count) * 1.6),
        };
      });
  }

  function linksOf(shown) {
    var byIndex = Object.create(null);
    shown.forEach(function (n) {
      byIndex[n.index] = n;
    });
    var out = [];
    data.edges.forEach(function (e) {
      var source = byIndex[e[0]];
      var target = byIndex[e[1]];
      if (!source || !target || view.edges.indexOf(e[2]) < 0) return;
      out.push({ source: source, target: target, kind: e[2] });
    });
    return out;
  }

  // ---- Start positions: from the order of the nodes only, so each visit gives the same map ----

  function layoutGroups(items) {
    var cellW = 128;
    var cellH = 116;
    var aspect = size.width / cellW / (size.height / cellH);
    var cols = Math.max(1, Math.ceil(Math.sqrt(items.length * aspect)));
    items.forEach(function (n, i) {
      n.x = ((i % cols) + 0.5) * cellW;
      n.y = (Math.floor(i / cols) + 0.5) * cellH;
    });
  }

  function layoutNodes(items, edges) {
    var ideal = Math.max(36, 90 - items.length * 0.6);
    var pullX = 1.2;
    var pullY = (pullX * size.width) / size.height;
    var steps = 120;
    items.forEach(function (n, i) {
      var r = ideal * 0.6 * Math.sqrt(i + 0.5);
      n.x = Math.cos(i * 2.399963) * r;
      n.y = Math.sin(i * 2.399963) * r;
    });
    for (var step = 0; step < steps; step++) {
      var limit = ideal * 0.5 * (1 - step / steps);
      items.forEach(function (n) {
        n.fx = -n.x * pullX;
        n.fy = -n.y * pullY;
      });
      eachPair(items, function (a, b, dx, dy, dist) {
        var push = (ideal * ideal) / (dist * dist);
        a.fx -= dx * push;
        a.fy -= dy * push;
        b.fx += dx * push;
        b.fy += dy * push;
      });
      edges.forEach(function (l) {
        var dx = l.target.x - l.source.x;
        var dy = l.target.y - l.source.y;
        var pull = Math.sqrt(dx * dx + dy * dy) / ideal;
        l.source.fx += dx * pull;
        l.source.fy += dy * pull;
        l.target.fx -= dx * pull;
        l.target.fy -= dy * pull;
      });
      items.forEach(function (n) {
        var force = Math.sqrt(n.fx * n.fx + n.fy * n.fy) || 1;
        var move = Math.min(force, limit) / force;
        n.x += n.fx * move;
        n.y += n.fy * move;
      });
    }
    for (var pass = 0; pass < 60; pass++) {
      var moved = false;
      eachPair(items, function (a, b, dx, dy, dist) {
        var gap = a.r + b.r + 8 - dist;
        if (gap <= 0.01) return;
        moved = true;
        a.x -= ((dx / dist) * gap) / 2;
        a.y -= ((dy / dist) * gap) / 2;
        b.x += ((dx / dist) * gap) / 2;
        b.y += ((dy / dist) * gap) / 2;
      });
      if (!moved) break;
    }
    // Use the whole stage. Stretching only adds distance, so nothing overlaps after it.
    var box = bounds(items);
    var stretch = ((size.width / size.height) * (box.bottom - box.top)) / (box.right - box.left);
    items.forEach(function (n) {
      if (stretch > 1) n.x *= Math.min(stretch, 2);
      else n.y *= Math.min(1 / stretch, 2);
    });
  }

  function bounds(items) {
    var box = { left: Infinity, right: -Infinity, top: Infinity, bottom: -Infinity };
    items.forEach(function (n) {
      box.left = Math.min(box.left, n.x - n.r);
      box.right = Math.max(box.right, n.x + n.r);
      box.top = Math.min(box.top, n.y - n.r);
      box.bottom = Math.max(box.bottom, n.y + n.r);
    });
    return items.length ? box : { left: 0, right: 1, top: 0, bottom: 1 };
  }

  function eachPair(items, fn) {
    for (var i = 0; i < items.length; i++) {
      for (var j = i + 1; j < items.length; j++) {
        var dx = items[j].x - items[i].x;
        var dy = items[j].y - items[i].y;
        if (dx === 0 && dy === 0) dx = 0.1;
        fn(items[i], items[j], dx, dy, Math.sqrt(dx * dx + dy * dy));
      }
    }
  }

  // ---- Elements ----

  function isCoverage() {
    return view.id === "coverage";
  }

  function setStageVisible(show) {
    stage.hidden = !show;
    if (coverageEl) coverageEl.hidden = show;
  }

  function hasCoverage(n) {
    return (n.type === "file" || n.type === "namespace") && n.covered != null && n.total != null;
  }

  // A long namespace loses its front, because its last parts tell it apart. First all sizes are
  // read, then all names change: a layout for each name would take seconds.
  function cutFronts(names) {
    var long = names.filter(function (el) {
      return el.scrollWidth > el.clientWidth;
    });
    if (!long.length) return;
    var pen = document.createElement("canvas").getContext("2d");
    pen.font = getComputedStyle(long[0]).font;
    var cuts = long.map(function (el) {
      var room = el.clientWidth - 1; // It is rounded.
      var chars = Array.from(el.textContent);
      var low = 1;
      var high = chars.length - 1;
      while (low < high) {
        var mid = (low + high) >> 1;
        if (pen.measureText("\u2026" + chars.slice(mid).join("")).width > room) low = mid + 1;
        else high = mid;
      }
      return "\u2026" + chars.slice(low).join("");
    });
    long.forEach(function (el, i) {
      el.textContent = cuts[i];
    });
  }

  function coverageTiles() {
    var query = searchEl ? searchEl.value.trim().toLowerCase() : "";
    var tiles = [];
    data.nodes.forEach(function (n) {
      if (!hasCoverage(n)) return;
      if (
        query &&
        n.title.toLowerCase().indexOf(query) < 0 &&
        n.id.toLowerCase().indexOf(query) < 0 &&
        (n.group || "").toLowerCase().indexOf(query) < 0
      ) {
        return;
      }
      tiles.push(n);
    });
    return tiles;
  }

  function rebuildCoverage() {
    if (!coverageEl) return;
    coverageEl.textContent = "";
    var tiles = coverageTiles();
    if (!tiles.length) {
      coverageEl.appendChild(
        document.createTextNode(
          data.nodes.some(hasCoverage)
            ? "No file or namespace matches the filter."
            : "This build has no documentation coverage data. Add a symbol index to see file and namespace tiles."
        )
      );
      if (statusEl) statusEl.textContent = "No coverage tiles.";
      return;
    }
    var byGroup = Object.create(null);
    tiles.forEach(function (n) {
      var g = n.group || "";
      (byGroup[g] = byGroup[g] || []).push(n);
    });
    var groups = Object.keys(byGroup).sort();
    var maxTotal = 1;
    tiles.forEach(function (n) {
      maxTotal = Math.max(maxTotal, n.total || 1);
    });
    groups.forEach(function (g) {
      var section = document.createElement("section");
      section.className = "da-map-cov-group";
      var heading = document.createElement("h3");
      heading.className = "da-map-cov-heading";
      heading.textContent = g || "(no module)";
      section.appendChild(heading);
      var grid = document.createElement("div");
      grid.className = "da-map-cov-grid";
      byGroup[g]
        .sort(function (a, b) {
          return a.title.localeCompare(b.title);
        })
        .forEach(function (n) {
          var total = Math.max(1, n.total || 1);
          var covered = n.covered || 0;
          var ratio = covered / total;
          var side = 48 + Math.sqrt(total / maxTotal) * 56;
          var tile = document.createElement("a");
          tile.className = "da-map-cov-tile da-map-cov-" + n.type;
          tile.href = nodeUrl(n);
          tile.title = n.title + " — " + covered + " / " + total + " documented";
          tile.setAttribute("aria-label", tile.title);
          tile.style.width = side + "px";
          tile.style.height = side + "px";
          tile.style.setProperty("--map-coverage-ratio", String(ratio));
          var label = document.createElement("span");
          label.className = "da-map-cov-label";
          label.textContent = covered + "/" + total;
          var name = document.createElement("span");
          name.className = "da-map-cov-name";
          name.textContent =
            n.type === "file" ? n.title.slice(n.title.lastIndexOf("/") + 1) : n.title;
          tile.appendChild(label);
          tile.appendChild(name);
          grid.appendChild(tile);
        });
      section.appendChild(grid);
      coverageEl.appendChild(section);
    });
    cutFronts(Array.from(coverageEl.querySelectorAll(".da-map-cov-namespace .da-map-cov-name")));
    if (statusEl) {
      statusEl.textContent =
        tiles.length + (tiles.length === 1 ? " file or namespace." : " files and namespaces.");
    }
  }

  function rebuild() {
    if (isCoverage()) {
      rebuildCoverage();
      return;
    }
    setStageVisible(true);
    var graph = select();
    nodes = graph.nodes;
    links = graph.links;
    focused = null;
    gesture = null;
    measure();
    if (graph.grouped) layoutGroups(nodes);
    else layoutNodes(nodes, links);

    svg.textContent = "";
    rootEl = svgEl("g", { class: "da-map-root" }, svg);
    links.forEach(function (l) {
      l.el = svgEl("line", { class: "da-map-edge da-map-edge-" + l.kind }, rootEl);
    });
    namesEl = svgEl("g", { "aria-hidden": "true" });
    nodes.forEach(function (n) {
      n.startX = n.x;
      n.startY = n.y;
      n.links = [];
      n.el = n.type === "group" ? groupElement(n) : nodeElement(n);
      n.el.addEventListener("focus", function () {
        focused = n;
        highlight(n);
        if (!gesture) bringIntoView(n);
      });
      n.el.addEventListener("blur", function () {
        focused = null;
        highlight(null);
      });
      n.el.addEventListener("pointerenter", function () {
        if (!gesture) highlight(n);
      });
      n.el.addEventListener("pointerleave", function () {
        if (!gesture) highlight(focused);
      });
      n.el.addEventListener("pointerdown", function (ev) {
        startGesture(ev, n);
      });
    });
    links.forEach(function (l) {
      l.source.links.push(l);
      l.target.links.push(l);
    });
    rootEl.appendChild(namesEl);
    nodes.forEach(place);
    measureText();
    fit();
    describe(graph);
  }

  function nodeElement(n) {
    var el = svgEl("a", {
      class: "da-map-node da-map-node-" + n.type,
      href: n.url,
      "aria-label": NODE_NAMES[n.type] + ": " + n.title,
    }, rootEl);
    svgEl("title", {}, el).textContent = NODE_NAMES[n.type] + ": " + n.title;
    svgEl("circle", { class: "da-map-ring", r: 14.5 }, el);
    svgEl("path", { class: "da-map-shape", d: SHAPES[n.type] }, el);
    nameElement(n, "da-map-label", shorten(n.title, 22));
    return el;
  }

  function groupElement(n) {
    var el = svgEl("g", {
      class: "da-map-node da-map-node-group",
      role: "button",
      tabindex: 0,
      "aria-label": "Open group " + n.title + ", " + n.count + " nodes",
    }, rootEl);
    svgEl("title", {}, el).textContent = n.title;
    svgEl("circle", { class: "da-map-ring", r: n.r + 5 }, el);
    svgEl("circle", { class: "da-map-shape", r: n.r }, el);
    n.countEl = svgEl("text", { class: "da-map-count" }, el);
    n.countEl.textContent = n.count;
    nameElement(n, "da-map-group-title", shorten(n.title, 18));
    el.addEventListener("click", function () {
      if (!blockClick) enterGroup(n.group);
    });
    el.addEventListener("keydown", function (ev) {
      if (ev.key !== "Enter" && ev.key !== " ") return;
      ev.preventDefault();
      enterGroup(n.group);
    });
    return el;
  }

  // The name is not a child of the node: a later shape would be drawn over it.
  function nameElement(n, className, text) {
    n.name = svgEl("g", { class: "da-map-name" }, namesEl);
    n.plate = svgEl("rect", { class: "da-map-plate", rx: 2 }, n.name);
    n.label = svgEl("text", { class: className }, n.name);
    n.label.textContent = text;
  }

  // The sizes of the texts in pixels, at the normal text size.
  function measureText() {
    svg.style.setProperty("--map-text-scale", "1");
    nodes.forEach(function (n) {
      var box = n.label.getBBox();
      n.nameBox = { width: box.width, up: -box.y, down: box.y + box.height };
      n.shapeBox = n.el.querySelector(".da-map-shape").getBBox();
      if (n.countEl) n.countBox = n.countEl.getBBox();
    });
  }

  function place(n) {
    var at = "translate(" + n.x + "," + n.y + ")";
    n.el.setAttribute("transform", at);
    n.name.setAttribute("transform", at);
    n.links.forEach(function (l) {
      l.el.setAttribute("x1", l.source.x);
      l.el.setAttribute("y1", l.source.y);
      l.el.setAttribute("x2", l.target.x);
      l.el.setAttribute("y2", l.target.y);
    });
  }

  // Shows the name of the node. For a node with links, also its neighbours, and dims the rest.
  function highlight(n) {
    svg.querySelectorAll(".da-map-on, .da-map-front").forEach(function (el) {
      el.classList.remove("da-map-on", "da-map-front");
    });
    svg.classList.toggle("da-map-dim", !!n && n.type !== "group");
    if (!n) return;
    var on = function (m) {
      m.el.classList.add("da-map-on");
      m.name.classList.add("da-map-on");
    };
    on(n);
    n.links.forEach(function (l) {
      l.el.classList.add("da-map-on");
      on(l.source);
      on(l.target);
    });
    n.name.classList.add("da-map-front");
    namesEl.appendChild(n.name); // Above the other names.
  }

  function describe(graph) {
    if (backBtn) backBtn.hidden = openGroup === null;
    if (statusEl) {
      var text = graph.matches === 0
        ? "No nodes."
        : graph.grouped
          ? graph.matches + " nodes in " + graph.total + " groups. Open a group to see its nodes."
          : graph.matches + (graph.matches === 1 ? " node." : " nodes.");
      if (openGroup !== null) text = "Group " + (openGroup || "(no group)") + ": " + text;
      var rest = graph.total - graph.nodes.length;
      if (rest > 0) {
        text += " The first " + graph.nodes.length + " are shown, " + rest + " more are not. Use the filter to find them.";
      }
      statusEl.textContent = text;
    }
    if (!legendEl) return;
    legendEl.textContent = "";
    if (graph.grouped) {
      legendEntry("Group with its number of nodes", function (icon) {
        svgEl("circle", { class: "da-map-shape", r: 10 }, svgEl("g", { class: "da-map-node-group" }, icon));
      });
      return;
    }
    view.nodes.forEach(function (type) {
      legendEntry(NODE_NAMES[type], function (icon) {
        svgEl("path", { class: "da-map-shape", d: SHAPES[type] }, svgEl("g", { class: "da-map-node-" + type }, icon));
      });
    });
    view.edges.forEach(function (kind) {
      legendEntry(EDGE_NAMES[kind], function (icon) {
        svgEl("line", { class: "da-map-edge da-map-edge-" + kind, x1: -20, x2: 20, y1: 0, y2: 0 }, icon);
      }, 42);
    });
  }

  function legendEntry(name, drawIcon, width) {
    var w = width || 26;
    var item = document.createElement("li");
    drawIcon(svgEl("svg", {
      width: w,
      height: 26,
      viewBox: -w / 2 + " -13 " + w + " 26",
      "aria-hidden": "true",
    }, item));
    item.appendChild(document.createTextNode(name));
    legendEl.appendChild(item);
  }

  // ---- Zoom and pan ----

  function measure() {
    var width = stage.clientWidth || 800;
    var height = Math.round(Math.max(360, Math.min(520, width * 0.55)));
    if (width === size.width && height === size.height) return false;
    size = { width: width, height: height };
    svg.setAttribute("width", width);
    svg.setAttribute("height", height);
    svg.setAttribute("viewBox", "0 0 " + width + " " + height);
    return true;
  }

  function applyTransform() {
    rootEl.setAttribute(
      "transform",
      "translate(" + transform.x + "," + transform.y + ") scale(" + transform.k + ")"
    );
    // Text keeps a readable size when the map is small.
    svg.style.setProperty("--map-text-scale", String(1 / Math.min(1, transform.k)));
    hideCrowdedLabels();
  }

  // A name shows only when no shape and no earlier name is in its place, so zooming in shows
  // more names. The count of a group shows only when it fits in the circle. Sizes are in pixels.
  function hideCrowdedLabels() {
    var k = transform.k;
    var scale = Math.max(1, k); // Of the text on the screen.
    var small = 1 / Math.min(1, k); // From pixels of text to map units, when the map is small.
    var shapes = nodes.map(function (n) {
      var b = n.shapeBox;
      return {
        node: n,
        left: (n.x + b.x) * k,
        right: (n.x + b.x + b.width) * k,
        top: (n.y + b.y) * k,
        bottom: (n.y + b.y + b.height) * k,
      };
    });
    var placed = [];
    nodes.forEach(function (n) {
      var offset = n.type === "group" ? n.r + 2 + 13 * small : -13 - 3 * small;
      n.label.setAttribute("y", offset);
      // The plate covers what is behind the name of the node under the pointer or with the focus.
      n.plate.setAttribute("x", (-n.nameBox.width * small) / 2 - 2 * small);
      n.plate.setAttribute("y", offset - n.nameBox.up * small);
      n.plate.setAttribute("width", (n.nameBox.width + 4) * small);
      n.plate.setAttribute("height", (n.nameBox.up + n.nameBox.down) * small);
      var x = n.x * k;
      var y = (n.y + offset) * k;
      var half = (n.nameBox.width * scale) / 2 + 1;
      var box = {
        left: x - half,
        right: x + half,
        top: y - n.nameBox.up * scale,
        bottom: y + n.nameBox.down * scale,
      };
      var clear = function (p) {
        return p.node === n || p.left >= box.right || p.right <= box.left ||
          p.top >= box.bottom || p.bottom <= box.top;
      };
      var free = shapes.every(clear) && placed.every(clear);
      if (free) placed.push(box);
      n.name.classList.toggle("da-map-crowded", !free);
      if (!n.countEl) return;
      n.countEl.setAttribute("y", 4 * small);
      var room = 2 * n.r * k;
      var fits = n.countBox.width * scale + 4 <= room && n.countBox.height * scale <= room;
      n.countEl.classList.toggle("da-map-hidden", !fits);
    });
  }

  function fit() {
    var box = bounds(nodes);
    var padX = Math.min(66, size.width * 0.1);
    var padY = 26;
    var k = Math.min(
      1.2,
      (size.width - 2 * padX) / (box.right - box.left),
      (size.height - 2 * padY) / (box.bottom - box.top)
    );
    minZoom = Math.min(0.3, k / 2);
    transform = {
      k: k,
      x: size.width / 2 - (k * (box.left + box.right)) / 2,
      y: size.height / 2 - (k * (box.top + box.bottom)) / 2,
    };
    applyTransform();
  }

  // The point of the map at `px`, `py` stays there.
  function zoomAt(px, py, factor) {
    var k = Math.min(MAX_ZOOM, Math.max(minZoom, transform.k * factor));
    transform.x = px - ((px - transform.x) * k) / transform.k;
    transform.y = py - ((py - transform.y) * k) / transform.k;
    transform.k = k;
    applyTransform();
  }

  function zoomCentre(factor) {
    zoomAt(size.width / 2, size.height / 2, factor);
  }

  function pan(dx, dy) {
    transform.x += dx;
    transform.y += dy;
    applyTransform();
  }

  function bringIntoView(n) {
    var margin = 30;
    var x = n.x * transform.k + transform.x;
    var y = n.y * transform.k + transform.y;
    var dx = Math.max(margin - x, 0) + Math.min(size.width - margin - x, 0);
    var dy = Math.max(margin - y, 0) + Math.min(size.height - margin - y, 0);
    if (dx || dy) pan(dx, dy);
  }

  // ---- Pointer: a node moves, the background pans ----

  function startGesture(ev, node) {
    if (ev.button !== 0 || !ev.isPrimary || gesture) return;
    blockClick = false;
    gesture = {
      pointer: ev.pointerId,
      node: node,
      fromX: ev.clientX,
      fromY: ev.clientY,
      startX: node ? node.x : transform.x,
      startY: node ? node.y : transform.y,
      moved: false,
    };
  }

  svg.addEventListener("pointerdown", function (ev) {
    startGesture(ev, null); // A node has started its own gesture before.
  });

  svg.addEventListener("pointermove", function (ev) {
    if (!gesture || ev.pointerId !== gesture.pointer) return;
    if (!(ev.buttons & 1)) {
      endGesture(ev); // The button went up outside, before the capture.
      return;
    }
    var dx = ev.clientX - gesture.fromX;
    var dy = ev.clientY - gesture.fromY;
    if (!gesture.moved) {
      if (Math.sqrt(dx * dx + dy * dy) < DRAG_START) return;
      gesture.moved = true;
      // Only now: with a capture from the start, a plain click would not reach the node.
      svg.setPointerCapture(ev.pointerId);
      svg.classList.add("da-map-dragging");
    }
    if (gesture.node) {
      gesture.node.x = gesture.startX + dx / transform.k;
      gesture.node.y = gesture.startY + dy / transform.k;
      place(gesture.node);
    } else {
      transform.x = gesture.startX + dx;
      transform.y = gesture.startY + dy;
      applyTransform();
    }
  });

  function endGesture(ev) {
    if (!gesture || ev.pointerId !== gesture.pointer) return;
    if (gesture.moved) {
      // The click after a drag comes before the timer.
      blockClick = true;
      window.setTimeout(function () {
        blockClick = false;
      }, 0);
    }
    gesture = null;
    hideCrowdedLabels();
    svg.classList.remove("da-map-dragging");
    highlight(focused);
  }
  svg.addEventListener("pointerup", endGesture);
  svg.addEventListener("pointercancel", endGesture);

  svg.addEventListener(
    "click",
    function (ev) {
      if (blockClick) ev.preventDefault();
    },
    true
  );
  // The browser must not drag the link itself.
  svg.addEventListener("dragstart", function (ev) {
    ev.preventDefault();
  });

  svg.addEventListener(
    "wheel",
    function (ev) {
      ev.preventDefault();
      var rect = svg.getBoundingClientRect();
      var unit = ev.deltaMode === 1 ? 0.05 : ev.deltaMode ? 1 : 0.002;
      zoomAt(
        ev.clientX - rect.left,
        ev.clientY - rect.top,
        Math.pow(2, -ev.deltaY * unit * (ev.ctrlKey ? 10 : 1))
      );
    },
    { passive: false }
  );

  // ---- Keyboard: arrows move the focused node, or the map when the map has the focus ----

  svg.addEventListener("keydown", function (ev) {
    if (ev.ctrlKey || ev.metaKey || ev.altKey) return;
    var dx = ev.key === "ArrowLeft" ? -1 : ev.key === "ArrowRight" ? 1 : 0;
    var dy = ev.key === "ArrowUp" ? -1 : ev.key === "ArrowDown" ? 1 : 0;
    if (dx || dy) {
      if (focused) {
        focused.x += dx * ARROW_STEP;
        focused.y += dy * ARROW_STEP;
        place(focused);
        bringIntoView(focused);
        hideCrowdedLabels();
      } else {
        pan(-dx * 40, -dy * 40);
      }
    } else if (ev.key === "+" || ev.key === "=") {
      zoomCentre(1.25);
    } else if (ev.key === "-") {
      zoomCentre(0.8);
    } else {
      return;
    }
    ev.preventDefault();
  });

  // ---- Buttons ----

  function enterGroup(name) {
    openGroup = name;
    rebuild();
    if (backBtn) backBtn.focus();
  }

  function onClick(id, fn) {
    var el = document.getElementById(id);
    if (el) el.addEventListener("click", fn);
  }

  onClick("da-map-back", function () {
    var left = openGroup;
    openGroup = null;
    rebuild();
    var target = nodes.filter(function (n) {
      return n.type === "group" && n.group === left;
    })[0];
    (target ? target.el : svg).focus();
  });
  onClick("da-map-zoom-in", function () {
    zoomCentre(1.25);
  });
  onClick("da-map-zoom-out", function () {
    zoomCentre(0.8);
  });
  onClick("da-map-reset", function () {
    nodes.forEach(function (n) {
      n.x = n.startX;
      n.y = n.startY;
    });
    nodes.forEach(place);
    fit();
  });

  document.querySelectorAll(".da-map-view-btn").forEach(function (btn) {
    btn.addEventListener("click", function () {
      var id = btn.getAttribute("data-da-map-view");
      var next =
        VIEWS.filter(function (v) {
          return v.id === id;
        })[0] || VIEWS[0];
      var wasCoverage = isCoverage();
      view = next;
      openGroup = null;
      document.querySelectorAll(".da-map-view-btn").forEach(function (b) {
        b.classList.toggle("da-map-view-active", b === btn);
        b.setAttribute("aria-pressed", b === btn ? "true" : "false");
      });
      document.querySelectorAll(".da-map-panel").forEach(function (panel) {
        panel.hidden = panel.getAttribute("data-da-map-view") !== view.id;
      });
      if (isCoverage()) {
        setStageVisible(false);
        rebuild();
      } else {
        if (wasCoverage) setStageVisible(true);
        rebuild();
      }
    });
  });

  if (searchEl) {
    searchEl.addEventListener("input", function () {
      if (isCoverage()) rebuildCoverage();
      else rebuild();
    });
  }
  window.addEventListener("resize", function () {
    if (isCoverage() || stage.hidden) return;
    if (measure()) fit();
  });
  rebuild();
})();
