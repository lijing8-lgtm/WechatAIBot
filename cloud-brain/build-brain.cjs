// build-brain.cjs — 从仓库 data/ 出厂语料打包 brain/config.json + brain/corpus.json
// 用法: node cloud-brain/build-brain.cjs   (仓库根目录执行)
// 产物: cloud-brain/config.json  cloud-brain/corpus.json
// 上云: scp 到 ECS /opt/wechatbot-ai/brain/ 后自动热加载 (mtime 缓存, 免重启)
// 版本: 改语料后手动 bump corpus.meta.json 的 version (客户端 ?v= 比对增量下发)
"use strict";
const fs = require("fs");
const path = require("path");

const ROOT = path.join(__dirname, "..");
const DATA = path.join(ROOT, "data");
const OUT = __dirname;

// ---------- config.json (与客户端硬编码默认值逐一相等 = 零行为漂移) ----------
// timing/reply_pace 对齐 reply_pace.rs; emoji 对齐 emoji_codes.rs hash%10<3;
// smalltalk 对齐 reply_pipeline.rs is_smalltalk (28 词表 + ≤6 字); kb 对齐 kb_context_builder/kb_embedding。
const config = {
  version: 1,
  updated_at: new Date().toISOString(),
  timing: {
    fast_base_ms: 1000,
    fast_per_char_ms: 80,
    natural_base_ms: 2000,
    natural_per_char_ms: 150,
    cap_ms: 15000,
    jitter_pct_max: 40,
    bubble_gap_min_ms: 1500,
    bubble_gap_max_ms: 3000,
    split_min_chars: 25,
    split_max_chars: 90,
    split_max_bubbles: 2,
    split_min_seg_chars: 6,
  },
  emoji: { open_num: 3, open_den: 10 },
  smalltalk: {
    max_len: 6,
    words: [
      "在吗", "在么", "在吗在", "有人吗", "有人在吗", "你好", "您好", "哈喽", "嗨",
      "早上好", "晚上好", "中午好", "谢谢", "谢了", "感谢", "好的", "好滴", "好哒",
      "收到", "嗯", "嗯嗯", "哦", "噢", "行", "ok", "辛苦了", "麻烦你了", "晚安",
    ],
  },
  kb: { prompt_threshold: 0.35, max_prompt_items: 3, q_trunc: 100, a_trunc: 200, embed_threshold: 0.7 },
  decide: { enabled: true, timeout_ms: 30000, refresh_minutes: 60 },
};

// ---------- corpus.json (出厂语料: 行业包 + base_common + 内置人设预设) ----------
let corpusVersion = 1;
const metaPath = path.join(OUT, "corpus.meta.json");
if (fs.existsSync(metaPath)) {
  corpusVersion = JSON.parse(fs.readFileSync(metaPath, "utf8")).version || 1;
}

const packsDir = path.join(DATA, "packs");
const packs = {};
for (const f of fs.readdirSync(packsDir)) {
  if (!f.endsWith(".json")) continue; // 跳过 .bak_* / .kwbak 残件
  const raw = fs.readFileSync(path.join(packsDir, f), "utf8");
  const obj = JSON.parse(raw); // 解析校验, 坏文件直接失败
  const key = f.replace(/\.json$/, "");
  packs[key] = obj;
}

const personaRaw = JSON.parse(fs.readFileSync(path.join(DATA, "persona.json"), "utf8"));
const builtins = (personaRaw.presets || []).filter((p) => p && p.is_builtin);

const corpus = {
  version: corpusVersion,
  generated_at: new Date().toISOString(),
  persona: { active_hint: personaRaw.active || "microai_sales", presets: builtins },
  packs,
};

fs.writeFileSync(path.join(OUT, "config.json"), JSON.stringify(config, null, 2));
fs.writeFileSync(path.join(OUT, "corpus.json"), JSON.stringify(corpus));
const entryTotal = Object.values(packs).reduce((n, p) => n + ((p.entries && p.entries.length) || 0), 0);
console.log(`config.json  v${config.version}`);
console.log(`corpus.json  v${corpusVersion}  packs=${Object.keys(packs).length} entries=${entryTotal} persona_presets=${builtins.length} bytes=${JSON.stringify(corpus).length}`);
