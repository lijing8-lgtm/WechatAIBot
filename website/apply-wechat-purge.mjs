// 全站清除"微信"关键词 (老板 9/5 下午令: SEO头部也清)
import fs from 'fs';
import path from 'path';
const ROOT = 'D:/minimax_backup/workspace/WechatAIBot-Rust/website';
const FILES = ['index.html', 'faq/index.html', 'features/index.html', 'articles/weixin-kefu-auto-reply/index.html'];

// 顺序敏感: 长词组优先
const REP = [
  ['微信 AI 自动回复软件', '桌面 AI 自动回复软件'],
  ['微信AI自动回复软件', '桌面AI自动回复软件'],
  ['微信AI自动回复常见问题', 'AI自动回复常见问题'],
  ['微信客服自动回复', '智能客服自动回复'],
  ['微信自动回复会被封号吗', 'AI自动回复会被封号吗'],
  ['微信自动回复封号', '自动回复封号风险'],
  ['微信客服机器人', '智能客服机器人'],
  ['微信AI客服多少钱', 'AI客服多少钱'],
  ['微信营销工具', '私域营销工具'],
  ['微信人工客服替代', '人工客服替代'],
  ['微信4.1自动回复', '4.1全版本自动回复'],
  ['自动回复微信', '自动回复消息'],
  ['微信消息', '客户消息'],
  ['微信AI客服', 'AI客服'],
  ['微信客服知识库', '智能客服知识库'],
  ['微信机器人功能对比', '客服机器人功能对比'],
  ['微信AI定制', 'AI智能定制'],
  ['微信合规吗', '账号合规吗'],
  ['登录微信', '登录账号'],
  ['微信在线', '聊天平台在线'],
  ['微信 4.1 全版本兼容', '主流聊天平台 4.1 全版本兼容'],
  ['微信4.1全版本', '主流聊天平台4.1全版本'],
  ['支持微信4.1全版本', '支持主流聊天平台4.1全版本'],
  ['微信进程', '聊天平台进程'],
  ['微信协议', '平台协议'],
  ['微信号', '账号'],
  ['个人微信', '个人聊天账号'],
  ['企业微信客服', '企业版聊天客服'],
  ['企业微信', '企业版聊天'],
  ['微信客服接口', '官方客服接口'],
  ['微信客服', '官方客服'],
  ['微信协议外挂风险', '协议外挂风险'],
  ['微信官方公告', '平台官方公告'],
  ['微信营销软件', '营销软件'],
  ['微信版本', '平台版本'],
  ['支持哪些微信', '支持哪些平台'],
  ['微信扫码', '扫码'],
  ['微信', '聊天平台'], // 兜底
];

let total = 0;
for (const f of FILES) {
  const p = path.join(ROOT, f);
  let t = fs.readFileSync(p, 'utf8');
  let before = (t.match(/微信/g) || []).length;
  for (const [k, v] of REP) t = t.split(k).join(v);
  fs.writeFileSync(p, t);
  const after = (t.match(/微信/g) || []).length;
  console.log(`${f}: ${before} -> ${after}`);
  total += after;
}
console.log(total === 0 ? 'ALL CLEAN' : `RESIDUAL ${total}`);
process.exit(total === 0 ? 0 : 1);