// v5.8.15 icon fix: legacy `.brand :global(svg path)` rule repainted the home icon's
// house body in brand color, which is invisible on the brand-colored active pill
// (only the door polyline stayed white -> the "arch" the boss spotted).
// The rule was written for the login-page V logo; `.brand` no longer holds a standalone icon.
const fs = require('fs');
const p = 'D:\\minimax_backup\\workspace\\WechatAIBot-Rust\\src\\App.svelte';
let s = fs.readFileSync(p, 'utf8');
const eol = s.includes('\r\n') ? '\r\n' : '\n';

const OLD = [
  '  /* 登录页 V logo 换渐变色 (旧 #00A0C0 → token) */',
  '  .auth-logo :global(svg path), .brand :global(svg path) { stroke: var(--accent); }',
].join(eol);

const NEW = [
  '  /* 登录页 V logo 换渐变色 (旧 #00A0C0 → token) */',
  '  /* v5.8.15 (老板 9/14 抓出"主页图标不对"): 这条原来还带 `.brand :global(svg path)`。',
  '     那是 .brand 里还挂着产品 logo 图标的年代留下的; 现在 .brand 里只有"主页"按钮,',
  '     而按钮 active 态底色就是 var(--accent) —— 该规则把房子主体的 path 描边也刷成品牌色,',
  '     品牌色画在品牌色底上 = 看不见, 只剩未被命中的门(polyline)白描边 → 顶栏图标成一个小拱形。',
  '     图标本就该跟按钮文字同色 (active 白 / idle 品牌色), 交给 currentColor, 故删掉 .brand 段。 */',
  '  .auth-logo :global(svg path) { stroke: var(--accent); }',
].join(eol);

const n = s.split(OLD).length - 1;
if (n !== 1) { console.log('FAIL: anchor count=' + n + ' (expected 1)'); process.exit(1); }
s = s.replace(OLD, NEW);
fs.writeFileSync(p, s, 'utf8');

// verification: old selector must be gone, new one present exactly once
const after = fs.readFileSync(p, 'utf8');
const bad = after.includes('.brand :global(svg path)');
const good = (after.split('.auth-logo :global(svg path) { stroke: var(--accent); }').length - 1) === 1;
console.log('OLD_SELECTOR_GONE=' + (!bad) + ' NEW_SELECTOR_OK=' + good);
console.log('BROKEN_PLACEHOLDER=' + after.includes('BROKEN_PLACEHOLDER'));
console.log(!bad && good ? 'ICON_FIX_APPLIED' : 'ICON_FIX_FAILED');
