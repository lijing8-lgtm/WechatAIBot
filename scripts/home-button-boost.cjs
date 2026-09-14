// 老板 9/14 令: "运行总览"按钮加大强化 + 文案考量
// 决策: 文案 运行总览 -> 主页 (导航按钮用功能词非内容词, 用户心智是"回主页");
//       视觉: 常驻品牌色渐变胶囊+投影 (旧版不激活时透明灰字 = 根本不像按钮, 用户"找不到返回首页")
const fs = require('fs');
const path = require('path');
const p = path.join(__dirname, '..', 'src', 'App.svelte');
let s = fs.readFileSync(p, 'utf8');
const eol = s.includes('\r\n') ? '\r\n' : '\n';
function block(lines) { return lines.join(eol); }
let n = 0;
function rep(from, to) {
  if (!s.includes(from)) { console.error('MISS: ' + from.slice(0, 60)); process.exit(1); }
  s = s.split(from).join(to);
  n++;
}
// 1) 文案 + 提示语 + 图标 (16px 房子)
rep('<Icon name="home" size={14} />',
    '<Icon name="home" size={17} />');
rep('<span>运行总览</span>', '<span>主页</span>');
rep('title="运行总览 (实时事件流 / 联系人画像)"',
    'title="回主页 (运行状态 · 实时事件 · 联系人画像)"');
// 2) 默认态: 透明→常驻品牌色胶囊 (看得出的"可点")
rep(block([
  '  .brand-home {',
  '    display: inline-flex; align-items: center; gap: 5px;',
  '    height: 26px; padding: 0 10px; border-radius: 6px;',
  '    background: transparent; border: 1px solid transparent;',
  '    color: var(--text-2); font-size: 13px; font-weight: 600;',
  '    cursor: pointer; font-family: var(--font);',
  '    transition: background var(--motion-fast), color var(--motion-fast), border-color var(--motion-fast);',
  '  }',
  '  .brand-home:hover { background: var(--surface-2); color: var(--fg); border-color: var(--border); }',
]), block([
  '  .brand-home {',
  '    display: inline-flex; align-items: center; gap: 6px;',
  '    height: 30px; padding: 0 14px; border-radius: 8px;',
  '    background: var(--accent-dim, color-mix(in srgb, var(--accent) 12%, transparent));',
  '    border: 1px solid color-mix(in srgb, var(--accent) 34%, transparent);',
  '    color: var(--accent); font-size: 14.5px; font-weight: 700;',
  '    cursor: pointer; font-family: var(--font);',
  '    box-shadow: 0 1px 5px color-mix(in srgb, var(--accent) 22%, transparent);',
  '    transition: background var(--motion-fast), color var(--motion-fast), border-color var(--motion-fast), box-shadow var(--motion-fast), filter var(--motion-fast);',
  '  }',
  '  .brand-home:hover { filter: brightness(1.08); border-color: var(--accent); box-shadow: 0 2px 9px color-mix(in srgb, var(--accent) 30%, transparent); }',
]));
// 3) 激活态: 更实的品牌色填充
rep(block([
  '  .brand-home.active {',
  '    background: color-mix(in srgb, var(--accent) 14%, transparent);',
  '    color: var(--accent);',
  '    border-color: color-mix(in srgb, var(--accent) 32%, transparent);',
  '  }',
]), block([
  '  .brand-home.active {',
  '    background: var(--accent);',
  '    color: #fff;',
  '    border-color: var(--accent);',
  '    box-shadow: 0 2px 10px color-mix(in srgb, var(--accent) 40%, transparent);',
  '  }',
]));
// 4) 侧栏首位补"主页"入口 (用户习惯扫侧栏找首页; v5.15 移除后投诉"找不到返回首页" — 双入口刻意冗余)
rep(block([
  '      <!-- A18+合并(老板 9/3 拍板): 人设页整体并入资料页; 套包人设不单独展示, 启用套包=话术+人设一体切换 -->',
]), block([
  '      <!-- A18+合并(老板 9/3 拍板): 人设页整体并入资料页; 套包人设不单独展示, 启用套包=话术+人设一体切换 -->',
  '      <!-- v5.8.15 (老板 9/14 令 "用户找不到返回首页"): 侧栏首位补主页入口, 与顶栏"主页"按钮双入口 -->',
  '      <button class:active={page === "home"} onclick={() => page = "home"}><Icon name="home" size={17} />主页</button>',
]));
// 5) 帮助文案同步 (教学里"运行总览"→"主页")
rep('左侧栏切换页面,顶栏"运行总览"随时回到主页。下面挨个介绍。',
    '左侧栏切换页面,点"主页"按钮随时回来。下面挨个介绍。');
rep('1. 运行总览(打开软件默认进入的页面)',
    '1. 主页(打开软件默认进入的页面)');
rep('(回到"运行总览", 点击"开始运行"按钮)',
    '(回到"主页", 点击"开始运行"按钮)');
fs.writeFileSync(p, s);
console.log('OK, ' + n + ' replacements applied');
