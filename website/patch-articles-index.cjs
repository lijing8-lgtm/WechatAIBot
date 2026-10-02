// 给 webroot 文章索引页插入「公众号 · 企业微信」分区 (老板令 2026-10-03)
// 跑法(服务器): node patch-articles-index.cjs /var/www/dingdang.asia/microai/articles/index.html
const fs = require("fs");
const p = process.argv[2];
let s = fs.readFileSync(p, "utf8");

const SECTION = `<section class="section section--tint">
  <div class="container">
    <div class="sec-head reveal">
      <div class="eyebrow"><i>06</i> 公众号 · 企业微信</div>
      <h2 class="sec-title">公众号 · 企业微信</h2>
      <p class="sec-sub">官方渠道的 AI 接待怎么开通、话术怎么写、阵地怎么选 —— 云端值守不占电脑。</p>
    </div>
    <div class="grid grid-3">
      <a class="card reveal" href="../articles/wecom-ai-kefu-bot/">
        <div class="ic-box"><svg viewBox="0 0 24 24"><path d="M12 3l7 4v5c0 4.5-3 7.5-7 9-4-1.5-7-4.5-7-9V7z"/><path d="M9 12l2 2 4-4"/></svg></div>
        <h3>企业微信AI客服怎么开通</h3>
        <p>官方接口路线与三条路线对比</p>
        <div class="taglist"><span>企微</span></div>
      </a>
      <a class="card reveal" style="--d:60ms" href="../articles/wechat-kf-ai-reception/">
        <div class="ic-box b"><svg viewBox="0 0 24 24"><path d="M4 5h16v11H9l-5 4z"/><path d="M8 9h8M8 12h5"/></svg></div>
        <h3>微信客服 AI 自动回复</h3>
        <p>视频号/小程序/官网一个后台接管</p>
        <div class="taglist"><span>微信客服</span></div>
      </a>
      <a class="card reveal" style="--d:120ms" href="../articles/gzh-keyword-vs-ai/">
        <div class="ic-box c"><svg viewBox="0 0 24 24"><path d="M4 4h16v12H7l-3 3z"/><path d="M8 8h8M8 11h6"/></svg></div>
        <h3>关键词自动回复 vs AI</h3>
        <p>公众号回复升级与官方规则</p>
        <div class="taglist"><span>公众号</span></div>
      </a>
      <a class="card reveal" href="../articles/wecom-welcome-templates/">
        <div class="ic-box d"><svg viewBox="0 0 24 24"><path d="M5 4h14v12H8l-3 3z"/><path d="M8 8h8M8 11h8"/></svg></div>
        <h3>企微欢迎语话术 30 句</h3>
        <p>6 类场景直接抄的模板库</p>
        <div class="taglist"><span>话术</span></div>
      </a>
      <a class="card reveal" style="--d:60ms" href="../articles/qiwei-or-weixin-for-kefu/">
        <div class="ic-box e"><svg viewBox="0 0 24 24"><circle cx="9" cy="9" r="5"/><path d="M4 20c0-3 2.5-5 5-5s5 2 5 5"/><circle cx="17" cy="8" r="3.5"/><path d="M14.5 14.5c2.8 0 5.5 2 5.5 5"/></svg></div>
        <h3>企微还是个人微信做客服</h3>
        <p>选型对比与三种组合打法</p>
        <div class="taglist"><span>选型</span></div>
      </a>
    </div>
  </div>
</section>

<section class="section">
  <div class="container">
    <div class="sec-head reveal">
      <div class="eyebrow"><i>07</i> 微信生态玩法</div>`;

const MARK = `<div class="eyebrow"><i>06</i> 微信生态玩法</div>
      <h2 class="sec-title">微信生态玩法</h2>
      <p class="sec-sub">平台新功能、AI 助手、小店与送礼 —— 和你的接待链路有什么交集。</p>
    </div>`;
const REPL = `<div class="eyebrow"><i>07</i> 微信生态玩法</div>
      <h2 class="sec-title">微信生态玩法</h2>
      <p class="sec-sub">平台新功能、AI 助手、小店与送礼 —— 和你的接待链路有什么交集。</p>
    </div>`;

if (s.includes("公众号 · 企业微信")) { console.log("ALREADY_PATCHED"); process.exit(0); }
if (!s.includes(MARK)) { console.error("MARK_NOT_FOUND"); process.exit(1); }
// 微信生态玩法 section 开头是 <section class="section">\n  <div class="container">\n    <div class="sec-head reveal">\n      <div class="eyebrow"><i>06</i> 微信生态玩法</div>
const SEC_OPEN = `<section class="section">
  <div class="container">
    <div class="sec-head reveal">
      <div class="eyebrow"><i>07</i> 微信生态玩法</div>`;
const idx = s.indexOf(MARK);
// 回退到本 section 的 <section 起点处插入
const before = s.slice(0, idx);
const secStart = before.lastIndexOf('<section class="section">');
if (secStart < 0) { console.error("SECTION_START_NOT_FOUND"); process.exit(1); }
const head = s.slice(0, secStart);
const tail = s.slice(secStart).replace(MARK, REPL); // 原 06 区块改为 07
s = head + SECTION + "\n\n" + tail;
fs.writeFileSync(p, s);
console.log("PATCHED", s.length, "bytes");
