(() => {
  const MAP = window.__DEMO_MAP || [];
  const seen = (window.__strs = new Set()); const out = (window.__out = new Set());
  const plain = (v) => v && typeof v === "object" && Object.getPrototypeOf(v) === Object.prototype;
  const hash = (s) => { let h = 2166136261; for (const c of s) h = Math.imul(h ^ c.charCodeAt(0), 16777619); return h >>> 0; };
  const DIRS = ["Projects", "Games", "Videos", "Program Files", "Windows", "Users", "AppData", "Library", "Cache", "Build", "Assets", "Docker", "Backups", "Music", "Photos", "Downloads", "SDKs", "Tools", "Engine", "Data", "Packages", "Shaders", "Logs", "Datasets", "Archives", "Models", "Textures", "Recordings", "node_modules", "target", "dist", "vendor"];
  const FILES = ["capture", "dataset", "backup", "setup", "texture", "model", "render", "recording", "archive", "image", "bundle", "cache", "export", "build", "snapshot", "scene"];
  // file-map trees: every name replaced by a generic one (same input -> same output), roots and "…" kept
  const tree = (n, depth, used) => {
    let name = n.name;
    if (depth > 0 && name !== "…") {
      const h = hash(name), ext = !n.children && !n.dir ? (/\.[a-z0-9]{1,5}$/i.exec(name)?.[0] ?? "") : "";
      name = ext || !(n.children || n.dir) ? `${FILES[h % FILES.length]}-${(h >>> 8) % 900 + 100}${ext}` : DIRS[h % DIRS.length];
      while (used.has(name)) name += " 2";
      used.add(name);
    }
    out.add(name); const kids = new Set();
    return { ...n, name, path: n.path == null ? null : (depth ? `demo:\\${hash(n.path)}` : n.path), children: n.children?.map((c) => tree(c, depth + 1, kids)) };
  };
  const clean = (v) => {
    if (typeof v === "string") { seen.add(v); const r = MAP.reduce((s, [a, b]) => s.replace(new RegExp(a, "gi"), b), v); out.add(r); return r; }
    if (Array.isArray(v)) return v.map(clean);
    if (plain(v)) {
      if ("name" in v && "size" in v && "path" in v && ("children" in v || "dir" in v)) return tree(v, 0, new Set());
      const o = {}; for (const k in v) o[k] = clean(v[k]); return o;
    }
    return v;
  };
  window.__devresDemo = clean;
})();
