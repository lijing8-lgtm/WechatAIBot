// 批次D 第4篇 (taobao-seller-wechat-reply): sitemap/footer/校验清单 集成。锚点断言, 可重入。
const fs = require("fs");
const path = require("path");
const root = path.join(__dirname, "..", "website");
let fail = 0;
const assert = (c, m) => { if (!c) { console.log("ASSERT FAIL:", m); fail++; } };
const patch = (file, fn) => {
  const p = path.join(root, file);
  const s = fs.readFileSync(p, "utf8");
  const out = fn(s);
  if (out !== s) { fs.writeFileSync(p, out); console.log("PATCHED", file); }
  else console.log("skip    ", file);
};
const slug = "taobao-seller-wechat-reply";

patch("sitemap.xml", s => {
  if (s.includes(slug)) return s;
  const anchor = `    <loc>https://dingdang.asia/microai/articles/wecom-auto-reply-guide/</loc>`;
  assert(s.split(anchor).length === 2, "sitemap: wecom loc anchor unique");
  const i = s.indexOf(anchor);
  const j = s.indexOf("</url>", i) + 6;
  return s.slice(0, j) + `
  <url>
    <loc>https://dingdang.asia/microai/articles/${slug}/</loc>
    <lastmod>2026-09-15</lastmod>
    <changefreq>monthly</changefreq>
    <priority>0.7</priority>
  </url>` + s.slice(j);
});

patch("index.html", s => {
  if (s.includes(`/microai/articles/${slug}/`)) return s;
  const anchor = `<a href="/microai/articles/wecom-auto-reply-guide/">企业微信自动回复设置</a>`;
  assert(s.split(anchor).length === 2, "index: wecom link anchor unique");
  return s.replace(anchor, anchor + `
        <a href="/microai/articles/${slug}/">淘宝卖家微信接待</a>`);
});

patch("validate-pages.cjs", s => {
  let out = s;
  if (!out.includes(`articles/${slug}/index.html`)) {
    const a1 = `  "articles/weixin-group-auto-reply/index.html",`;
    assert(out.split(a1).length === 2, "validator: files anchor unique");
    out = out.replace(a1, a1 + `\n  "articles/${slug}/index.html",`);
  }
  if (!out.includes(`"${slug}"`)) {
    const a2 = `"weixin-group-auto-reply"`;
    assert(out.split(a2).length === 2, "validator: must anchor unique");
    out = out.replace(a2, a2 + `, "${slug}"`);
  }
  return out;
});

console.log(fail ? "PATCH FAILED: " + fail : "PATCH ALL OK");
process.exit(fail ? 1 : 0);
