// SEO 批次D (2026-09-15 夜班): 3篇新文章(下班回复/免费盘点/企微教程)的 sitemap+首页footer 集成
// ⚠ 与并行会话共写同一工作区: 本脚本只做锚点断言的"加法", 不删不改任何既有行, 可重入。
// 另: 并行会话的 weixin-group-auto-reply 一并补进 footer 列表(加法, 若对方已加则跳过)。
const fs = require("fs");
const path = require("path");
const root = path.join(__dirname, "..", "website");
let fail = 0;
const assert = (c, m) => { if (!c) { console.log("ASSERT FAIL:", m); fail++; } };

function patch(file, fn) {
  const p = path.join(root, file);
  let s = fs.readFileSync(p, "utf8");
  const out = fn(s);
  if (out !== s) { fs.writeFileSync(p, out); console.log("PATCHED", file); }
  else console.log("skip    ", file);
}

const NEW3 = [
  ["weixin-after-hours-reply", "下班后微信自动回复"],
  ["free-wechat-auto-reply", "免费自动回复方案盘点"],
  ["wecom-auto-reply-guide", "企业微信自动回复设置"],
];

// 1) sitemap: 锚在并行会话的 group 块后追加 3 条
patch("sitemap.xml", s => {
  const groupBlock = "articles/weixin-group-auto-reply";
  assert(s.includes(groupBlock), "sitemap: 并行会话的 group 条目必须在(先跑对方或重试)");
  const missing = NEW3.filter(([slug]) => !s.includes(slug));
  if (!missing.length) return s;
  const art = slug => `  <url>
    <loc>https://dingdang.asia/microai/articles/${slug}/</loc>
    <lastmod>2026-09-15</lastmod>
    <changefreq>monthly</changefreq>
    <priority>0.7</priority>
  </url>`;
  const anchor = `  <url>
    <loc>https://dingdang.asia/microai/articles/weixin-group-auto-reply/</loc>
    <lastmod>2026-09-15</lastmod>
    <changefreq>monthly</changefreq>
    <priority>0.7</priority>
  </url>`;
  if (!s.includes(anchor)) { // 对方块字段可能不同, 退化为行级锚
    const i = s.indexOf(groupBlock);
    assert(i > 0, "sitemap: group loc line");
    const j = s.indexOf("</url>", i);
    return s.slice(0, j + 6) + "\n" + missing.map(([slug]) => art(slug)).join("\n") + s.slice(j + 6);
  }
  return s.replace(anchor, [anchor, ...missing.map(([slug]) => art(slug))].join("\n"));
});

// 2) index footer 文章列表: getting-started 行后追加 4 条(我的3篇+并行会话的群文章)
patch("index.html", s => {
  const anchor = `<a href="/microai/articles/weikeai-getting-started/">微客AI上手教程</a>`;
  assert(s.split(anchor).length === 2, "index: getting-started anchor unique");
  const links = [
    [`weixin-group-auto-reply`, `微信群自动回复`],
    ...NEW3,
  ].filter(([slug]) => !s.includes(`/microai/articles/${slug}/`));
  if (!links.length) return s;
  const add = links.map(([slug, t]) => `
        <a href="/microai/articles/${slug}/">${t}</a>`).join("");
  return s.replace(anchor, anchor + add);
});

// 3) 校验清单 +4 (含并行会话的群文章)
patch("validate-pages.cjs", s => {
  const files = ["weixin-after-hours-reply", "free-wechat-auto-reply", "wecom-auto-reply-guide", "weixin-group-auto-reply"];
  const missing = files.filter(f => !s.includes(`articles/${f}/index.html`));
  if (!missing.length) return s;
  const anchor = `  "articles/weixin-voice-to-text/index.html",`;
  assert(s.split(anchor).length === 2, "validator: voice anchor unique");
  return s.replace(anchor, anchor + "\n" + missing.map(f => `  "articles/${f}/index.html",`).join("\n"));
});

// 4) sitemap must-list 同步(validator 第5节)
patch("validate-pages.cjs", s => {
  const want = ["weixin-after-hours-reply", "free-wechat-auto-reply", "wecom-auto-reply-guide", "weixin-group-auto-reply"];
  const missing = want.filter(k => !s.includes(`"${k}"`));
  if (!missing.length) return s;
  const anchor = `"weishang-auto-reply"`;
  assert(s.split(anchor).length === 2, "validator: must anchor unique");
  return s.replace(anchor, anchor + ", " + missing.map(k => `"${k}"`).join(", "));
});

console.log(fail ? "PATCH FAILED: " + fail : "PATCH ALL OK");
process.exit(fail ? 1 : 0);
