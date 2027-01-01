(function () {
  var stemRules = true;
  function stem(w) {
    if (!stemRules || w.length < 4) return w;
    if (w.endsWith("ies") && w.length > 4) return w.slice(0, -3) + "y";
    if (w.endsWith("es") && w.length > 4) {
      var st = w.slice(0, -2);
      if (/[sxz]$/.test(st) || st.endsWith("ch") || st.endsWith("sh")) return st;
      if (!st.endsWith("s") && st.length >= 3) return st;
    }
    if (w.endsWith("s") && !w.endsWith("ss") && !w.endsWith("us")) return w.slice(0, -1);
    return w;
  }
  function wordTokens(word) {
    var lower = word.toLowerCase();
    var parts = [];
    var chars = word.split("");
    var start = 0;
    for (var i = 1; i < chars.length; i++) {
      var prev = chars[i - 1];
      var cur = chars[i];
      var boundary =
        (cur === cur.toUpperCase() && cur !== cur.toLowerCase() &&
          ((prev === prev.toLowerCase() && prev !== prev.toUpperCase()) || /\d/.test(prev))) ||
        (/\d/.test(cur) !== /\d/.test(prev));
      if (boundary) {
        var slice = chars.slice(start, i).join("");
        if (slice.length > 1) parts.push(slice.toLowerCase());
        start = i;
      }
    }
    var tail = chars.slice(start).join("");
    if (tail.length > 1) parts.push(tail.toLowerCase());
    if (lower.length > 1) parts.push(lower);
    parts.sort();
    var out = [];
    for (var j = 0; j < parts.length; j++) {
      if (!out.length || out[out.length - 1] !== parts[j]) out.push(parts[j]);
    }
    return out;
  }
  function tokenize(s) {
    var out = [];
    var cur = "";
    for (var i = 0; i < s.length; i++) {
      var c = s.charAt(i);
      if (/[\p{L}\p{N}]/u.test(c)) cur += c;
      else if (cur) {
        wordTokens(cur).forEach(function (t) {
          t = stem(t);
          if (t.length >= 2) out.push(t);
        });
        cur = "";
      }
    }
    if (cur) {
      wordTokens(cur).forEach(function (t) {
        t = stem(t);
        if (t.length >= 2) out.push(t);
      });
    }
    return out;
  }
  function shardKey(tok) {
    if (!tok) return "_";
    var a = tok.charAt(0);
    var b = tok.charAt(1);
    if (/[a-z]/.test(a)) {
      if (/[a-z0-9]/.test(b)) return a + b;
      return a;
    }
 	if (/[0-9]/.test(a)) {
      if (/[a-z0-9]/.test(b)) return a + b;
      return a;
    }
    return "_" + a.charCodeAt(0).toString(16);
  }
  function editLe1(a, b) {
    if (a === b) return true;
    if (Math.abs(a.length - b.length) > 1) return false;
    if (a.length === b.length) {
      var d = 0;
      for (var i = 0; i < a.length; i++) {
        if (a.charAt(i) !== b.charAt(i)) {
          d++;
          if (d > 1) return false;
        }
      }
      return d === 1;
    }
    var short = a.length < b.length ? a : b;
    var long = a.length < b.length ? b : a;
    var si = 0;
    var di = 0;
    var edits = 0;
    while (si < short.length && di < long.length) {
      if (short.charAt(si) === long.charAt(di)) {
        si++;
        di++;
      } else {
        edits++;
        if (edits > 1) return false;
        di++;
      }
    }
    return edits + (long.length - di) <= 1;
  }
  function scriptSrc(root, rel) {
    return root + "_docatlas/search/" + rel + ".js";
  }
  function ensureScript(root, name, rel) {
    var d = window.docatlas;
    if (d._cache[name]) return Promise.resolve(d._cache[name]);
    if (d._pending && d._pending[name]) return d._pending[name];
    d._pending = d._pending || {};
    d._pending[name] = new Promise(function (resolve, reject) {
      var s = document.createElement("script");
      s.src = scriptSrc(root, rel);
      s.async = true;
      s.onload = function () {
        resolve(d._cache[name]);
      };
      s.onerror = function () {
        reject(new Error("load " + name));
      };
      document.head.appendChild(s);
    });
    return d._pending[name];
  }
  function decodePosts(enc) {
    var sec = 0;
    var out = [];
    for (var i = 0; i < enc.length; i++) {
      sec += enc[i][0];
      out.push([sec, enc[i][1]]);
    }
    return out;
  }
  function postingsFor(index, token, isLast, groupFilter) {
    var sk = shardKey(token);
    var shard = index.shards[sk];
    if (!shard) return typoPosts(index, token, groupFilter);
    var out = [];
    var terms = shard.client || {};
    if (terms[token]) {
      decodePosts(terms[token]).forEach(function (p) {
        out.push([p[0], p[1]]);
      });
    }
    if (isLast) {
      Object.keys(terms).forEach(function (term) {
        if (term.indexOf(token) === 0 && term !== token) {
          decodePosts(terms[term]).forEach(function (p) {
            var imp = Math.max(1, Math.round(p[1] * 0.6));
            out.push([p[0], imp]);
          });
        }
      });
    }
    if (!out.length && token.length >= 5) return typoPosts(index, token, groupFilter);
    return filterPosts(out, index, groupFilter);
  }
  // meta.pages: [id, title, group, is API page, number of sections]. Finds the page of a section.
  function pageOf(meta, sec) {
    if (!meta.starts) {
      var at = 0;
      meta.starts = meta.pages.map(function (p) {
        var start = at;
        at += p[4];
        return start;
      });
    }
    var lo = 0;
    var hi = meta.starts.length - 1;
    while (lo < hi) {
      var mid = (lo + hi + 1) >> 1;
      if (meta.starts[mid] <= sec) lo = mid;
      else hi = mid - 1;
    }
    return meta.pages[lo];
  }
  function filterPosts(out, index, groupFilter) {
    if (groupFilter == null) return out;
    return out.filter(function (p) {
      return pageOf(index.meta, p[0])[2] === groupFilter;
    });
  }
  function typoPosts(index, token, groupFilter) {
    if (token.length < 5) return [];
    var sk = shardKey(token);
    var shard = index.shards[sk];
    if (!shard) return [];
    var out = [];
    var terms = shard.client || {};
    Object.keys(terms).forEach(function (term) {
      if (editLe1(token, term)) {
        decodePosts(terms[term]).forEach(function (p) {
          out.push([p[0], Math.max(1, Math.round(p[1] * 0.4))]);
        });
      }
    });
    return filterPosts(out, index, groupFilter);
  }
  function scoreQuery(index, q, groupFilter) {
    var tokens = tokenize(q);
    if (!tokens.length) return [];
    function tryScore(reqAll) {
      var acc = null;
      for (var ti = 0; ti < tokens.length; ti++) {
        var isLast = ti + 1 === tokens.length;
        var posts = postingsFor(index, tokens[ti], isLast, groupFilter);
        var map = {};
        posts.forEach(function (p) {
          map[p[0]] = (map[p[0]] || 0) + p[1];
        });
        if (!Object.keys(map).length && reqAll) return {};
        if (acc === null) acc = map;
        else if (reqAll) {
          var nx = {};
          Object.keys(acc).forEach(function (k) {
            if (map[k]) nx[k] = acc[k] + map[k];
          });
          acc = nx;
        } else {
          Object.keys(map).forEach(function (k) {
            acc[k] = (acc[k] || 0) + map[k];
          });
        }
        if (reqAll && !Object.keys(acc).length) return {};
      }
      return acc || {};
    }
    var scores = tryScore(true);
    if (!Object.keys(scores).length) scores = tryScore(false);
    return rankHits(index, scores, q);
  }
  function rankHits(index, scores, q) {
    var ql = q.trim().toLowerCase();
    var arr = [];
    Object.keys(scores).forEach(function (k) {
      var sec = parseInt(k, 10);
      var sc = scores[k];
      var page = pageOf(index.meta, sec);
      if (page[3] && page[1].toLowerCase() !== ql) sc = Math.round(sc * 0.7);
      arr.push([sec, sc]);
    });
    arr.sort(function (a, b) {
      return b[1] - a[1] || a[0] - b[0];
    });
    var per = {};
    var out = [];
    for (var i = 0; i < arr.length; i++) {
      var sec = arr[i][0];
      var page = pageOf(index.meta, sec)[0];
      per[page] = (per[page] || 0) + 1;
      if (per[page] > 3) continue;
      out.push(sec);
      if (out.length >= 15) break;
    }
    return out;
  }
  function highlight(text, tokens) {
    if (!text) return "";
    var low = text.toLowerCase();
    var mark = [];
    tokens.forEach(function (t) {
      var pos = low.indexOf(t);
      if (pos >= 0) mark.push([pos, pos + t.length]);
    });
    if (!mark.length) return escapeHtml(text);
    mark.sort(function (a, b) {
      return a[0] - b[0];
    });
    var html = "";
    var last = 0;
    mark.forEach(function (m) {
      html += escapeHtml(text.slice(last, m[0]));
      html += "<mark>" + escapeHtml(text.slice(m[0], m[1])) + "</mark>";
      last = m[1];
    });
    html += escapeHtml(text.slice(last));
    return html;
  }
  function escapeHtml(s) {
    return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  }
  function pageHref(root, pageId, slug) {
    var href = root + pageId.split("/").map(encodeURIComponent).join("/") + ".html";
    if (slug) href += "#" + slug;
    return href;
  }
  var recentKey = "docatlas-recent-search";
  function loadRecent() {
    try {
      return JSON.parse(localStorage.getItem(recentKey) || "[]");
    } catch (e) {
      return [];
    }
  }
  function saveRecent(q) {
    if (!q) return;
    var list = loadRecent().filter(function (x) {
      return x !== q;
    });
    list.unshift(q);
    if (list.length > 8) list.length = 8;
    try {
      localStorage.setItem(recentKey, JSON.stringify(list));
    } catch (e) {}
  }
  function bindSearch(root) {
    var dlg = document.getElementById("da-search-dlg");
    var backdrop = document.getElementById("da-search-backdrop");
    var input = document.getElementById("da-search-input");
    var results = document.getElementById("da-search-results");
    var filters = document.getElementById("da-search-filters");
    var hint = document.getElementById("da-search-hint");
    var openBtn = document.getElementById("da-search-open");
    if (!dlg || !input || !openBtn) return;
    var index = { meta: null, shards: {}, docs: {} };
    var activeGroup = null;
    var activeRow = -1;
    function open() {
      dlg.hidden = false;
      dlg.setAttribute("aria-hidden", "false");
      if (backdrop) backdrop.hidden = false;
      input.focus();
      input.select();
      ensureMeta().then(function () {
        renderRecent();
      });
    }
    function close() {
      dlg.hidden = true;
      dlg.setAttribute("aria-hidden", "true");
      if (backdrop) backdrop.hidden = true;
      activeRow = -1;
      openBtn.focus();
    }
    function ensureMeta() {
      if (index.meta) return Promise.resolve(index.meta);
      return ensureScript(root, "search/meta", "meta").then(function (m) {
        index.meta = m;
        buildFilters(m.groups);
        return m;
      });
    }
    function buildFilters(groups) {
      filters.innerHTML = "";
      var all = document.createElement("button");
      all.type = "button";
      all.className = "da-search-filter da-search-filter-active";
      all.textContent = "All";
      all.dataset.group = "";
      filters.appendChild(all);
      (groups || []).forEach(function (g, i) {
        var b = document.createElement("button");
        b.type = "button";
        b.className = "da-search-filter";
        b.textContent = g;
        b.dataset.group = String(i);
        filters.appendChild(b);
      });
      filters.addEventListener("click", function (e) {
        var t = e.target;
        if (!t || !t.classList.contains("da-search-filter")) return;
        filters.querySelectorAll(".da-search-filter").forEach(function (x) {
          x.classList.remove("da-search-filter-active");
        });
        t.classList.add("da-search-filter-active");
        activeGroup = t.dataset.group === "" ? null : parseInt(t.dataset.group, 10);
        runSearch();
      });
    }
    function loadShard(sk) {
      if (index.shards[sk]) return Promise.resolve(index.shards[sk]);
      // No word of the site starts like this, so there is no file to load.
      if (index.meta.shards.indexOf(sk) < 0) return Promise.resolve({ client: {} });
      return ensureScript(root, "search/terms/" + sk, "terms/" + sk).then(function (d) {
        index.shards[sk] = d;
        return d;
      });
    }
    function loadDocChunk(n) {
      if (index.docs[n]) return Promise.resolve(index.docs[n]);
      return ensureScript(root, "search/docs/" + n, "docs/" + n).then(function (d) {
        index.docs[n] = d;
        return d;
      });
    }
    function ensureShardsForQuery(q) {
      var tokens = tokenize(q);
      var jobs = tokens.map(function (t) {
        return loadShard(shardKey(t));
      });
      return Promise.all(jobs);
    }
    function sectionRow(sec) {
      var chunk = Math.floor(sec / index.meta.chunk);
      var off = sec % index.meta.chunk;
      return loadDocChunk(chunk).then(function (rows) {
        var row = rows[off];
        return {
          page: pageOf(index.meta, sec)[0],
          slug: row[0],
          title: pageOf(index.meta, sec)[1],
          heading: row[1],
          text: row[2],
        };
      });
    }
    function runSearch() {
      var q = input.value.trim();
      if (!q) {
        renderRecent();
        return;
      }
      hint.style.display = "none";
      ensureMeta()
        .then(function () {
          return ensureShardsForQuery(q);
        })
        .then(function () {
          var secs = scoreQuery(index, q, activeGroup);
          var tokens = tokenize(q);
          results.innerHTML = "";
          activeRow = -1;
          if (!secs.length) {
            results.innerHTML =
              '<p class="da-search-empty">No results. Try fewer words or check spelling.</p>';
            return;
          }
          var limit = Math.min(secs.length, 10);
          var pending = [];
          for (var i = 0; i < limit; i++) {
            pending.push(
              sectionRow(secs[i]).then(function (info) {
                var a = document.createElement("a");
                a.className = "da-search-hit";
                a.href = pageHref(root, info.page, info.slug);
                a.setAttribute("role", "option");
                a.innerHTML =
                  '<span class="da-search-hit-title">' +
                  escapeHtml(info.title) +
                  "</span>" +
                  '<span class="da-search-hit-head">' +
                  escapeHtml(info.heading) +
                  "</span>" +
                  '<span class="da-search-hit-snippet">' +
                  highlight(info.text, tokens) +
                  "</span>";
                return a;
              })
            );
          }
          return Promise.all(pending).then(function (nodes) {
            nodes.forEach(function (n) {
              results.appendChild(n);
            });
          });
        });
    }
    function renderRecent() {
      hint.style.display = "";
      results.innerHTML = "";
      var rec = loadRecent();
      if (!rec.length) return;
      var title = document.createElement("p");
      title.className = "da-search-recent-title";
      title.textContent = "Recent searches";
      results.appendChild(title);
      rec.forEach(function (q) {
        var b = document.createElement("button");
        b.type = "button";
        b.className = "da-search-recent";
        b.textContent = q;
        b.addEventListener("click", function () {
          input.value = q;
          runSearch();
        });
        results.appendChild(b);
      });
    }
    openBtn.addEventListener("click", open);
    // The dialog box lies over the backdrop, so a click beside the panel reaches the dialog.
    dlg.addEventListener("click", function (e) {
      if (e.target === dlg) close();
    });
    input.addEventListener("input", function () {
      runSearch();
    });
    input.addEventListener("keydown", function (e) {
      var items = results.querySelectorAll(".da-search-hit");
      if (e.key === "ArrowDown") {
        e.preventDefault();
        activeRow = Math.min(activeRow + 1, items.length - 1);
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        activeRow = Math.max(activeRow - 1, 0);
      } else if (e.key === "Enter" && activeRow >= 0 && items[activeRow]) {
        saveRecent(input.value.trim());
        window.location = items[activeRow].href;
        return;
      } else {
        return;
      }
      items.forEach(function (el, i) {
        el.classList.toggle("da-search-hit-active", i === activeRow);
      });
      if (items[activeRow]) items[activeRow].scrollIntoView({ block: "nearest" });
    });
    document.addEventListener("keydown", function (e) {
      if (e.key === "/" && !/input|textarea/i.test(document.activeElement.tagName)) {
        e.preventDefault();
        open();
      }
    });
    dlg.addEventListener("keydown", function (e) {
      if (e.key === "Escape") close();
    });
  }
  var rootEl = document.querySelector("link[href*='_docatlas/style.css']");
  var root = "";
  if (rootEl) {
    var href = rootEl.getAttribute("href") || "";
    var idx = href.indexOf("_docatlas/");
    if (idx >= 0) root = href.slice(0, idx);
  }
  bindSearch(root);
})();