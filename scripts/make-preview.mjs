// 构建 UI 预览目录: dist/ -> dist-preview/ + 注入 Tauri invoke 桩 (纯浏览器可跑)
// 用法: node scripts/make-preview.mjs   (先 npm run build)
import { cpSync, readFileSync, writeFileSync, existsSync, rmSync } from "node:fs";
import { join, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const dist = join(root, "dist");
const out = join(root, "dist-preview");
if (!existsSync(dist)) { console.error("dist/ 不存在, 先跑 vite build"); process.exit(1); }
rmSync(join(out, "assets"), { recursive: true, force: true });
cpSync(dist, out, { recursive: true, force: true });

const stub = `<script>
{ const q = new URLSearchParams(location.search);
  if (q.get("wk")) localStorage.setItem("wk_page", q.get("wk")); else localStorage.removeItem("wk_page");
  if (q.get("wkq")) localStorage.setItem("wk_q", "1"); else localStorage.removeItem("wk_q");
  if (q.get("theme")) localStorage.setItem("theme", q.get("theme")); }
window.__TAURI_INTERNALS__ = {
  transformCallback: (cb) => cb,
  metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
  plugins: {},
  invoke: (cmd, args) => {
    const D = window.__PREVIEW_DATA__;
    const map = {
      auth_status: () => ({ logged_in: true, username: "preview", plan: "trial", days_left: 30 }),
      stats_get: () => D.stats,
      wl_get: () => D.whitelist,
      profiles_list: () => D.profiles,
      rules_get: () => D.rules,
      kb_list: () => D.kb,
      persona_list: () => D.personas,
      kb_pack_list_available: () => D.packs,
      kb_pack_entries: () => [],
      kb_pack_state_info: () => ({ active: "generic" }),
      media_list: () => D.media,
      limits_status: () => D.quota,
      cloud_quota_fetch: () => ({ success: true, tier: "标准版", plan: "monthly", active: true, month_used: 120, monthly: 2800, bonus_left: 198, daily: 100, day_used: 5, month_reset_ts: 1760000000, month_anchored: true, license_state: "ok" }),
      pay_get_plans: () => ({ plans: D.plans }),
      pay_get_orders: () => [],
      fact_pending_list: () => [],
      kb_conflict_list: () => [],
      kb_auto_list: () => D.kb,
      kb_embed_count: () => ({ count: 12 }),
      get_reply_pace: () => ({ mode: "steady" }),
      get_my_nickname: () => "preview",
      get_always_on_top: () => false,
      set_close_behavior: () => null,
      set_window_size: () => null,
      updater_check_default: () => ({ update_available: false }),
      updater_get_cached_update: () => null,
      trigger_start_pids: () => [],
      license_refresh: () => ({ active: true, expires_at: "2027-01-01" }),
      report_pack: () => ({ ok: true }),
      kb_load: () => ({ ok: true }),
    };
    if (cmd.startsWith("plugin:event|")) return Promise.resolve(1);
    if (map[cmd]) return Promise.resolve(map[cmd](args));
    return Promise.resolve(null);
  },
};
</script>
<script>
window.__PREVIEW_DATA__ = {
  stats: { running: false, today: { replies: 42, llm_replies: 30, kb_hits: 9, cache_hits: 3, hit_rate: 28.5, avg_latency_ms: 2600, blacklist_skips: 1, group_skips: 2, dead_loops: 0, dedup_skips: 1 } },
  whitelist: ["张女士", "李先生"],
  profiles: [
    { chat_id: "wechat:张女士", message_count: 18, ai_profile: "关心物流时效, 喜欢 Monday 款式的补货提醒", user_profile: "VIP 客户, 只收顺丰" },
    { chat_id: "wechat:李先生", message_count: 5, ai_profile: "价格敏感, 常问优惠", user_profile: "" },
  ],
  rules: { strict_whitelist: false, running: false, reply_pace: "steady" },
  kb: [{ id: 1, q: "多少钱", a: "亲这款 ¥128, 今天下单有赠品", updated_at: "2026-09-15" }, { id: 2, q: "发什么快递", a: "默认顺丰, 江浙沪次日达", updated_at: "2026-09-10" }],
  personas: [],
  packs: [{ id: "general", name: "通用基础方案", desc: "销售顾问人设" }, { id: "beauty", name: "美妆行业方案", desc: "" }],
  media: [{ id: 1, kind: "image", name: "价目表.png", desc: "" }],
  quota: { tier: "标准版", state: "ok", used: 120, limit: 2800, remaining: 2680, week_left: 680, week_cap: 700, week_reset_ts: 1757900000, learn_chars_used: 4500, learn_chars_cap: 20000, cloud: { tier: "standard", used: 120, limit: 2800 } },
  plans: [
    { id: "std_monthly", name: "标准版", price: 68, cycle: "monthly" },
    { id: "std_quarterly", name: "标准版", price: 188, cycle: "quarterly" },
    { id: "std_yearly", name: "标准版", price: 398, cycle: "yearly" },
    { id: "pro_monthly", name: "专业版", price: 198, cycle: "monthly" },
    { id: "pro_quarterly", name: "专业版", price: 548, cycle: "quarterly" },
    { id: "pro_yearly", name: "专业版", price: 1188, cycle: "yearly" },
    { id: "unl_monthly", name: "无限版", price: 498, cycle: "monthly" },
    { id: "unl_quarterly", name: "无限版", price: 1388, cycle: "quarterly" },
    { id: "unl_yearly", name: "无限版", price: 2988, cycle: "yearly" },
  ],
};
</script>`;

const idx = join(out, "index.html");
let html = readFileSync(idx, "utf8");
html = html.replace("<head>", "<head>\n" + stub);
writeFileSync(idx, html);
console.log("dist-preview OK ->", out);
