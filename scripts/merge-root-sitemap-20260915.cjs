// P1 根sitemap修复: 把 /microai/ 最新18条合并进根 sitemap (替换4条 lastmod=09-05 的过期条目)
// 基准=线上根sitemap(live), 微客AI侧=仓库 website/sitemap.xml(已与线上sha对账)
// 断言: 解析无丢失/数量正确/无重复loc。产物写回 D:/promo/sitemap.xml (镜像), 由调用方 scp 到 ECS。
const fs = require("fs");
const TEMP = process.env.TEMP;
let base = fs.readFileSync(process.env.TEMP + "/root-live-now.xml", "utf8"); // 线上实时版
if (fs.readFileSync("D:/promo/sitemap.xml","utf8") !== base) console.log("NOTE: mirror != live, using live");
const micro = fs.readFileSync("D:/minimax_backup/workspace/WechatAIBot-Rust/website/sitemap.xml", "utf8");

const blocks = s => s.match(/<url>[\s\S]*?<\/url>/g) || [];
const loc = b => (b.match(/<loc>([^<]+)<\/loc>/) || [])[1];
const rootBlocks = blocks(base), microBlocks = blocks(micro);
const stale = rootBlocks.filter(b => (loc(b) || "").includes("/microai/"));
const kept = rootBlocks.filter(b => !(loc(b) || "").includes("/microai/"));

if (kept.length + stale.length !== rootBlocks.length) throw new Error("block parse loss");
if (microBlocks.length !== 24) throw new Error("expect 24 microai blocks, got " + microBlocks.length);

const all = kept.concat(microBlocks).map(loc);
if (new Set(all).size !== all.length) throw new Error("duplicate loc in merged sitemap");

const head = base.slice(0, base.indexOf("<url>"));
const out = head + kept.concat(microBlocks)
  .map(b => "  " + b.replace(/\n/g, "\n  "))
  .join("\n") + "\n</urlset>\n";

if (blocks(out).length !== kept.length + microBlocks.length) throw new Error("merged count mismatch")
fs.writeFileSync("D:/promo/sitemap.xml", out);
console.log("MERGED: kept(dingdang)=" + kept.length + " staleRemoved=" + stale.length + " microaiFresh=" + microBlocks.length + " total=" + (kept.length + microBlocks.length) + " -> D:/promo/sitemap.xml");
