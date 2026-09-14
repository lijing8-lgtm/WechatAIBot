// SEO 批次C (2026-09-15): 新增4篇长尾文章的全站互链 + sitemap 更新
// 全部锚点断言, 可重入 (已打过补丁则跳过)。node scripts/seo-batchC-20260915.cjs
const fs = require("fs");
const path = require("path");
const root = path.join(__dirname, "..", "website");
let fail = 0;
function assert(cond, msg) { if (!cond) { console.log("ASSERT FAIL:", msg); fail++; } }

function patch(file, fn) {
  const p = path.join(root, file);
  let s = fs.readFileSync(p, "utf8");
  const before = s;
  s = fn(s);
  if (s !== before) { fs.writeFileSync(p, s); console.log("PATCHED", file); }
  else console.log("skip    ", file, "(already patched)");
}

// 1) 首页 footer 文章列表 +4
patch("index.html", s => {
  const anchor = `<a href="/microai/articles/weikeai-getting-started/">微客AI上手教程</a>`;
  assert(s.split(anchor).length === 2, "index: getting-started anchor unique");
  if (s.includes("/microai/articles/weixin-voice-to-text/")) return s;
  const add = anchor + `
        <a href="/microai/articles/weixin-voice-to-text/">微信语音转文字</a>
        <a href="/microai/articles/weixin-faq-auto-answer/">重复问题自动应答</a>
        <a href="/microai/articles/weixin-message-overload/">消息太多分流法</a>
        <a href="/microai/articles/weishang-auto-reply/">微商自动回复方案</a>`;
  return s.replace(anchor, add);
});

// 2) features 延伸阅读 +2
patch("features/index.html", s => {
  const anchor = `<a href="/microai/articles/weikeai-getting-started/">上手教程: 从下载到第一条自动回复</a>`;
  assert(s.split(anchor).length === 2, "features: 延伸阅读 anchor unique");
  if (s.includes("/microai/articles/weixin-voice-to-text/")) return s;
  return s.replace(anchor, anchor + ` · <a href="/microai/articles/weixin-voice-to-text/">微信语音怎么转文字</a> · <a href="/microai/articles/weixin-faq-auto-answer/">重复问题自动应答</a>`);
});

// 3) 老文章 相关阅读行 各 +1 条新文章互链
const oldArticleLinks = [
  ["articles/auto-reply-software-comparison/index.html", `/microai/articles/weixin-faq-auto-answer/`, "重复问题自动应答怎么搭"],
  ["articles/weixin-auto-reply-setup/index.html", `/microai/articles/weixin-voice-to-text/`, "微信语音怎么转文字"],
  ["articles/weixin-ai-kefu-price/index.html", `/microai/articles/weishang-auto-reply/`, "微商自动回复方案"],
  ["articles/siyu-auto-reply-guide/index.html", `/microai/articles/weixin-message-overload/`, "消息太多回复不过来怎么办"],
  ["articles/weixin-kefu-auto-reply/index.html", `/microai/articles/weixin-faq-auto-answer/`, "常见问题自动回复怎么搭"],
];
for (const [file, href, title] of oldArticleLinks) {
  patch(file, s => {
    if (s.includes(href)) return s;
    const lineRe = /(相关阅读:<\/b>[\s\S]*?)(<\/p>)/;
    const m = s.match(lineRe);
    assert(m, file + ": 相关阅读 line found");
    if (!m) return s;
    return s.replace(lineRe, `$1 · <a href="${href}">${title}</a>$2`);
  });
}

// 4) sitemap: +4 URL, index/features lastmod → 2026-09-15
patch("sitemap.xml", s => {
  if (s.includes("weixin-voice-to-text")) return s;
  const gsBlock = `  <url>
    <loc>https://dingdang.asia/microai/articles/weikeai-getting-started/</loc>
    <lastmod>2026-09-14</lastmod>
    <changefreq>monthly</changefreq>
    <priority>0.7</priority>
  </url>`;
  assert(s.split(gsBlock).length === 2, "sitemap: getting-started block unique");
  const art = slug => `  <url>
    <loc>https://dingdang.asia/microai/articles/${slug}/</loc>
    <lastmod>2026-09-15</lastmod>
    <changefreq>monthly</changefreq>
    <priority>0.7</priority>
  </url>`;
  const add = [gsBlock, art("weixin-voice-to-text"), art("weixin-faq-auto-answer"), art("weixin-message-overload"), art("weishang-auto-reply")].join("\n");
  let out = s.replace(gsBlock, add);
  const idxOld = `    <loc>https://dingdang.asia/microai/</loc>
    <lastmod>2026-09-14</lastmod>`;
  assert(out.split(idxOld).length === 2, "sitemap: index lastmod anchor unique");
  out = out.replace(idxOld, idxOld.replace("2026-09-14", "2026-09-15"));
  const featOld = `    <loc>https://dingdang.asia/microai/features/</loc>
    <lastmod>2026-09-13</lastmod>`;
  assert(out.split(featOld).length === 2, "sitemap: features lastmod anchor unique");
  out = out.replace(featOld, featOld.replace("2026-09-13", "2026-09-15"));
  return out;
});

console.log(fail ? "PATCH FAILED: " + fail : "PATCH ALL OK");
process.exit(fail ? 1 : 0);
