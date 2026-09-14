// 生成 weixin-group-auto-reply 文章: 克隆 setup 文章模板, 替换头部/正文
const fs = require("fs");
const path = require("path");
const SRC = path.join(__dirname, "articles/weixin-auto-reply-setup/index.html");
const OUT_DIR = path.join(__dirname, "articles/weixin-group-auto-reply");
const OUT = path.join(OUT_DIR, "index.html");

let src = fs.readFileSync(SRC, "utf8");

/* ---- 1) head 元信息替换 ---- */
const meta = [
  [/<!--[\s\S]*?-->/g, ""],
  [/<title>[^<]*<\/title>/, "<title>微信群自动回复怎么设置? 2026 群聊 AI 接待方法与合规边界 | 微客AI助手</title>"],
  [/<meta name="description" content="[^"]*">/, '<meta name="description" content="个人微信群没有官方自动回复开关。2026 年给微信群设置自动回复的三条路: 企业微信群机器人、关键词提醒+人工、桌面 AI 助手白名单接管, 各自设置步骤与合规边界一次讲清。">'],
  [/<meta name="keywords" content="[^"]*">/, '<meta name="keywords" content="微信群自动回复,微信群机器人,群聊自动回复,微信社群运营,微信群管理,桌面AI助手">'],
  [/<link rel="canonical" href="[^"]*">/, '<link rel="canonical" href="https://dingdang.asia/microai/articles/weixin-group-auto-reply/">'],
  [/<meta property="og:title" content="[^"]*">/, '<meta property="og:title" content="微信群自动回复怎么设置? 2026 群聊 AI 接待方法与合规边界">'],
  [/<meta property="og:description" content="[^"]*">/, '<meta property="og:description" content="企业微信群机器人、关键词提醒、桌面 AI 助手三条路线, 设置步骤与红线。">'],
  [/<meta property="og:url" content="[^"]*">/, '<meta property="og:url" content="https://dingdang.asia/microai/articles/weixin-group-auto-reply/">'],
  [/<meta property="article:published_time" content="[^"]*">/, '<meta property="article:published_time" content="2026-09-15">'],
  [/<meta property="article:modified_time" content="[^"]*">/, '<meta property="article:modified_time" content="2026-09-15">'],
  [/"headline": "[^"]*"/, '"headline": "微信群自动回复怎么设置? 2026 群聊 AI 接待方法与合规边界"'],
  [/"description": "[^"]*"/, '"description": "给微信群设置自动回复的三条路线: 企业微信群机器人、关键词提醒+人工、桌面 AI 助手白名单接管。"'],
  [/"datePublished": "[^"]*"/, '"datePublished": "2026-09-15"'],
  [/"dateModified": "[^"]*"/, '"dateModified": "2026-09-15"'],
  [/articles\/weixin-auto-reply-setup\//g, "articles/weixin-group-auto-reply/"],
  [/{ "@type": "ListItem", "position": 2, "name": "微信自动回复怎么设置", "item": "https:\/\/dingdang.asia\/microai\/articles\/weixin-group-auto-reply\/" }/, '{ "@type": "ListItem", "position": 2, "name": "微信群自动回复怎么设置", "item": "https://dingdang.asia/microai/articles/weixin-group-auto-reply/" }'],
];
for (const [re, to] of meta) src = src.replace(re, to);

/* ---- 2) hero 替换 ---- */
const HERO = `<header class="hero">
  <div class="wrap">
    <div class="eyebrow">群聊场景</div>
    <h1>微信群自动回复怎么设置? 群聊 AI 接待的三条路与合规边界</h1>
    <div class="meta">
      <span>微客AI团队</span>
      <span>2026-09-15</span>
      <span>阅读约 6 分钟</span>
    </div>
  </div>
</header>

<article>
  <div class="wrap">

    <p>先说结论: <b>个人微信的群聊没有官方"自动回复"开关</b>, 群管理设置里翻不到, 也不用翻 —— 微信官方从产品层面就没提供。想在群里做到"有人问就有人答", 2026 年现实可走的是三条路: 企业微信群机器人(合规最稳)、关键词提醒+人工回复(半自动)、桌面 AI 助手白名单接管(全自动)。三条路的设置方法和红线都在这篇。</p>

    <h2><span class="num">1</span>路线一: 企业微信群机器人 —— 官方支持, 但只在企微群</h2>
    <p>如果你的社群可以接受迁移到<b>企业微信</b>, 这是唯一完全官方合规的群机器人方案: 群设置里添加「群机器人」, 拿到 webhook 地址后, 任何内部系统都能往群里推送通知、报表、关键词触发的自动答疑。</p>
    <div class="verdict"><b>边界:</b> 只对<b>企业微信群</b>生效, 客户要加的是企微号; 个人微信的群用不了。迁移有损耗, 适合新社群直接建在企微。</div>

    <h2><span class="num">2</span>路线二: 关键词提醒 + 人工回复 —— 半自动, 零风险</h2>
    <p>个人微信群想要"重要消息不漏", 最稳的折中是用桌面工具做<b>监听</b>而不是代答: 设一组关键词(报价、发货、售后), 群里出现就弹窗提醒你, 由人来回。好处是零账号风险、回复一定得体; 代价是人必须在电脑边。消息量小的社群, 这条路最划算。</p>

    <h2><span class="num">3</span>路线三: 桌面 AI 助手白名单接管 —— 全自动的正确姿势</h2>
    <p>想让 AI 直接在群里答疑, 走桌面方案。以<a href="/microai/" style="text-decoration:underline">微客AI助手</a>为例, 群聊场景的关键设置:</p>
    <div class="step-box">
      <p>① <b>只把群加进白名单</b>: 默认严格模式, 名单外的群一律不碰; ② <b>喂群场景知识库</b>: 群里问的多是活动规则、发货、售后政策, 全部录进学习资料; ③ <b>人设注明群规</b>: "只回答与产品相关的问题, 闲聊不接话, 不发广告"; ④ <b>敏感问题转人工</b>: 投诉、纠纷类弹窗提醒你来处理。</p>
    </div>
    <p>灰度建议: 先只在<b>私聊</b>开 AI 跑一两周, 确认回复质量后, 再把一两个不重要的群加进白名单试水, 最后扩大到主群。别一上来全量开。</p>

    <h2><span class="num">4</span>群聊自动回复的四条红线</h2>
    <table>
      <tr><th>红线</th><th>为什么</th></tr>
      <tr><td>不刷屏</td><td>AI 在群里连发几条长消息, 群成员体验极差, 还容易被举报</td></tr>
      <tr><td>不私加群成员营销</td><td>未经同意私加好友发广告, 是最快被封号的行为之一</td></tr>
      <tr><td>尊重退群/免打扰</td><td>成员说"别@我""退了", 就把他所在的会话移出白名单</td></tr>
      <tr><td>夜间静音</td><td>给 AI 接待设生效时段, 凌晨自动回复在群里观感很差</td></tr>
    </table>

    <h2>群聊场景的 4 个常见疑问</h2>
    <h3>微信群机器人是官方功能吗?</h3>
    <p>企业微信群机器人是官方功能; 个人微信没有官方机器人。任何宣称"个人微信群官方自动回复"的都是误解或营销话术。</p>
    <h3>群里只回被 @ 的消息可以做到吗?</h3>
    <p>取决于工具是否支持触发条件。选型时把"仅回复@消息 / 仅回复含关键词的消息"作为必选项来问, 能大幅降低群聊打扰。</p>
    <h3>会不会影响账号安全?</h3>
    <p>桌面方案只做你亲手也能做的事(看屏幕、敲键盘), 不碰协议层。真正的风险来自<b>行为不像人</b>: 刷屏、秒回长文、凌晨发言 —— 所以人设和时段设置比工具本身更重要。</p>
    <h3>私聊和群聊能分开设置吗?</h3>
    <p>能, 而且建议分开: 白名单按会话独立启用/停用, 私聊全开、群聊只挑两三个运营群, 出问题随时一键暂停。</p>

    <div class="related">
      <a href="/microai/articles/weixin-auto-reply-setup/"><b>设置教程</b>个人号 AI 自动回复设置全流程(十分钟)</a>
      <a href="/microai/articles/weixin-message-overload/"><b>消息分流</b>客户消息太多回不过来? 分流方案</a>
      <a href="/microai/articles/weixin-auto-reply-ban-risk/"><b>安全红线</b>自动回复的封号风险与合规用法</a>
    </div>


    <p><b>相关阅读:</b> <a href="/microai/articles/weixin-kefu-auto-reply/">五种技术路线对比</a> · <a href="/microai/articles/weixin-kefu-reply-templates/">客服话术模板 30 句</a> · <a href="/microai/articles/weixin-voice-to-text/">微信语音怎么转文字</a></p>

`;
const i1 = src.indexOf('<header class="hero">');
const i2 = src.indexOf('<div class="cta-band">');
if (i1 < 0 || i2 < 0) throw new Error("marker not found");
let suffix = src.slice(i2);
suffix = suffix
  .replace(/<h2>[^<]*<\/h2>/, "<h2>群聊不冷场, 私聊不漏人</h2>")
  .replace(/<p>[^<]*<\/p>\s*<a class="btn btn-dark"/, '<p>白名单按会话启停, 用你真实的群消息验 7 天。</p>\n      <a class="btn btn-dark"');
const out = src.slice(0, i1) + HERO + "    " + suffix;
fs.mkdirSync(OUT_DIR, { recursive: true });
fs.writeFileSync(OUT, out, "utf8");
console.log("written", OUT, fs.statSync(OUT).size, "bytes");
