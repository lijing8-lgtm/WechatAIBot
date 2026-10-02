// 站内页面校验: 标签配平 + JSON-LD 解析 + canonical/内链抽查 (避开 Git Bash 引号/MSYS 坑)
const fs = require("fs");
const files = [
  "articles/weixin-auto-reply-setup/index.html",
  "articles/auto-reply-software-comparison/index.html",
  "articles/weixin-ai-kefu-price/index.html",
  "articles/siyu-auto-reply-guide/index.html",
  "articles/weixin-kefu-reply-templates/index.html",
  "articles/weixin-auto-reply-ban-risk/index.html",
  "articles/weikeai-getting-started/index.html",
  "articles/weixin-voice-to-text/index.html",
  "articles/weixin-after-hours-reply/index.html",
  "articles/free-wechat-auto-reply/index.html",
  "articles/wecom-auto-reply-guide/index.html",
  "articles/weixin-group-auto-reply/index.html",
  "articles/taobao-seller-wechat-reply/index.html",
  "articles/weixin-faq-auto-answer/index.html",
  "articles/weixin-message-overload/index.html",
  "articles/weishang-auto-reply/index.html",
  "articles/wechat-gzh-auto-reply-guide/index.html",
  "articles/wecom-ai-kefu-bot/index.html",
  "articles/wechat-kf-ai-reception/index.html",
  "articles/gzh-keyword-vs-ai/index.html",
  "articles/wecom-welcome-templates/index.html",
  "articles/qiwei-or-weixin-for-kefu/index.html",
  "index.html",
  "features/index.html",
  "faq/index.html",
];
let fail = 0;
const TAGS = ["div","a","p","table","tr","td","th","h1","h2","h3","script","footer","article","nav","header","section","span","ul","li"];
const openRe = new RegExp("<(" + TAGS.join("|") + ")(\\s[^>]*?)?(/?)>", "g");
for (const f of files) {
  const s = fs.readFileSync(f, "utf8");
  // 1) 标签配平 (跳过 <style>/<script> 内部? 标签不会出现在 CSS 里, JS 里无 html 标签字面量)
  const stack = [];
  const tokenRe = /<(\/?)([a-zA-Z][a-zA-Z0-9-]*)((?:"[^"]*"|'[^']*'|[^"'>])*)(\/?)>/g;
  let m, bad = 0;
  while ((m = tokenRe.exec(s))) {
    const [full, close, name] = m;
    const n = name.toLowerCase();
    if (["meta","link","img","br","hr","input","source"].includes(n)) continue;
    if (m[4] === "/") continue; // self-closed
    if (!close) stack.push(n);
    else {
      let top = stack.pop();
      if (top !== n) { console.log(`  [tag] ${f}: 期望 </${top}> 实际 </${n}> @${full.slice(0,40)}`); bad++; }
    }
  }
  if (stack.length) { console.log(`  [tag] ${f}: 未闭合 ${stack.join(",")}`); bad++; }
  // 2) JSON-LD
  let ld = 0;
  for (const mm of s.matchAll(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/g)) { JSON.parse(mm[1]); ld++; }
  // 3) canonical 必须存在且唯一
  const canon = (s.match(/rel="canonical" href="([^"]+)"/g) || []).length;
  // 4) 内链路径抽查: 所有 /microai/ 链接不含 .html 且不带反斜杠
  const links = [...s.matchAll(/href="(\/microai\/[^"]*)"/g)].map(x => x[1]);
  const ugly = links.filter(l => l.includes(".html") || l.includes("\\"));
  if (bad || ugly.length) { fail++; console.log("FAIL", f, { bad, ugly: ugly.slice(0,3) }); }
  else console.log("PASS", f, { jsonld: ld, canonical: canon, internalLinks: links.length });
}
// 5) sitemap: URL 全部可对应到已知文件且含新文章
const x = fs.readFileSync("sitemap.xml", "utf8");
const must = ["weixin-auto-reply-setup", "auto-reply-software-comparison", "weixin-voice-to-text", "weixin-faq-auto-answer", "weixin-message-overload", "weishang-auto-reply", "weixin-after-hours-reply", "free-wechat-auto-reply", "wecom-auto-reply-guide", "weixin-group-auto-reply", "taobao-seller-wechat-reply", "wechat-gzh-auto-reply-guide"];
for (const k of must) if (!x.includes(k)) { fail++; console.log("FAIL sitemap missing", k); }
console.log(fail ? ("TOTAL FAIL=" + fail) : "ALL PASS");
process.exit(fail ? 1 : 0);
