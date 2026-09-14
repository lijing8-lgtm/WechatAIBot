// P7 FAQ 扩充 (2026-09-15 夜班): +6 问 (批次C/D 选题反哺), JSON-LD 同步。锚点断言, 可重入。
const fs = require("fs");
const p = "D:/minimax_backup/workspace/WechatAIBot-Rust/website/faq/index.html";
let s = fs.readFileSync(p, "utf8");
let fail = 0;
const assert = (c, m) => { if (!c) { console.log("ASSERT FAIL:", m); fail++; } };

// ---------- JSON-LD: 在最后一个 Question 后追加 6 个 ----------
const ldNew = [
  ["加油包没用完会清零吗?", "不会。加油包 19.8 元 700 条, 用不完不清零, 可以一直累计到用完为止, 不随月度额度刷新。"],
  ["套餐到期后会立刻停吗?", "套餐到期后自动回复会停止, 软件内会提前提醒; 续费后立即自动恢复, 无需重装或重新配置。"],
  ["客户发语音消息, AI 能接吗?", "能。微客AI读取微信自带「转文字」的转写结果来理解语音内容, 并以文字回复; 读不到的语音按留言处理提醒人工, 不硬答。"],
  ["微信群能自动接待吗?", "可以。白名单以会话为单位, 群和联系人一样可以加入; 建议只加售后群、客户群等业务群, 灌水群广告群不碰。"],
  ["企业微信的客户能用吗?", "微客AI面向个人聊天账号。企业微信建议用其官方自动回复功能, 或企微与桌面AI并用, 各管各的客户群。"],
  ["下班后无人值守可靠吗?", "电脑开机、聊天平台在线即持续接待; 知识库外的复杂问题会留言并弹窗提醒, 天亮后集中处理, 不会硬答。"],
];
if (!s.includes(`"name": "下班后无人值守可靠吗?"`)) {
  // JSON-LD 数组最后一个元素结尾无逗号: "...按年付费。" } }\n      ]
  const anchor = `觉得合适再按月或按年付费。" } }\n      ]`;
  assert(s.split(anchor).length === 2, "JSON-LD anchor unique");
  const lines = ldNew.map(([q, a]) => `        { "@type": "Question", "name": "${q}", "acceptedAnswer": { "@type": "Answer", "text": "${a}" } }`);
  s = s.replace(anchor, `觉得合适再按月或按年付费。" } },\n` + lines.join(",\n") + `\n      ]`);
}

// ---------- 正文: 价格额度区 +2 ----------
const qa = (q, a) => `      <div class="qa"><h3>${q}</h3><p>${a}</p></div>`;
if (!s.includes("加油包没用完会清零吗?")) {
  const priceAnchor = `<div class="qa"><h3>能先试用再付费吗?</h3><p>可以。注册即送 7 天体验版 500 条额度, 全部功能可用, 无需信用卡; 觉得合适再按月或按年付费。</p></div>`;
  assert(s.split(priceAnchor).length === 2, "价格区 anchor unique");
  const add2 = [
    qa("加油包没用完会清零吗?", "不会。加油包 19.8 元 700 条, 用不完不清零, 可以一直累计到用完为止, 不随月度额度刷新。"),
    qa("套餐到期后会立刻停吗?", "套餐到期后自动回复会停止, 软件内会提前提醒; 续费后立即自动恢复, 无需重装或重新配置。"),
  ].join("\n");
  s = s.replace(priceAnchor, priceAnchor + "\n" + add2);
}

// ---------- 正文: 平台/场景区 +4 (锚在「支持哪些平台版本」行后) ----------
if (!s.includes("微信群能自动接待吗?")) {
  const platAnchor = `<div class="qa"><h3>支持哪些平台版本? 需要企业版吗?</h3><p>支持主流桌面聊天平台 4.1 全版本, Windows 10/11 桌面运行, 不需要企业版, 客户用普通聊天账号加你就行。</p></div>`;
  assert(s.split(platAnchor).length === 2, "平台区 anchor unique");
  const add4 = [
    qa("客户发语音消息, AI 能接吗?", "能。微客AI读取微信自带「转文字」的转写结果来理解语音内容, 并以文字回复; 读不到的语音按留言处理提醒人工, 不硬答。"),
    qa("微信群能自动接待吗?", "可以。白名单以会话为单位, 群和联系人一样可以加入; 建议只加售后群、客户群等业务群, 灌水群广告群不碰。"),
    qa("企业微信的客户能用吗?", "微客AI面向个人聊天账号。企业微信建议用其官方自动回复功能, 或企微与桌面AI并用, 各管各的客户群。"),
    qa("下班后无人值守可靠吗?", "电脑开机、聊天平台在线即持续接待; 知识库外的复杂问题会留言并弹窗提醒, 天亮后集中处理, 不会硬答。"),
  ].join("\n");
  s = s.replace(platAnchor, platAnchor + "\n" + add4);
}

fs.writeFileSync(p, s);
console.log(fail ? "FAQ PATCH FAILED: " + fail : "FAQ PATCH OK (+6 Q&A, JSON-LD synced)");
process.exit(fail ? 1 : 0);
