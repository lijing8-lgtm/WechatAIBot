// 生成「公众号 · 企业微信 · 微信客服」SEO 文章组 (2026-10-03 老板令: 多写几篇 SEO 推广)
// 克隆 weixin-auto-reply-setup 模板, 替换 head 元信息 + hero/正文/相关阅读/CTA 块
// 跑法: node tools-gen-qy-gzh-articles.cjs   (在 website/ 目录下)
const fs = require("fs");
const path = require("path");
const SRC = path.join(__dirname, "articles", "weixin-auto-reply-setup", "index.html");

const DATE = "2026-10-03";

// ── 共用片段 ──────────────────────────────────────────────
function hero(eyebrow, h1, readMin) {
  return `<header class="hero">
  <div class="wrap">
    <div class="eyebrow">${eyebrow}</div>
    <h1>${h1}</h1>
    <div class="meta">
      <span>微客AI团队</span>
      <span>${DATE}</span>
      <span>阅读约 ${readMin} 分钟</span>
    </div>
  </div>
</header>

<article>
  <div class="wrap">
`;
}
const FOOT = `
  </div>
</article>
`;
function cta() {
  return `<div class="cta-band">
      <h2>十分钟接入, 试 7 天</h2>
      <p>无需绑卡付费, 用你真实的客户问题去验 —— 不合适就删。</p>
      <a class="btn btn-dark" href="/microai/#download">⬇ 立即下载 7 天免费试用</a>
    </div>
`;
}
function related(items) {
  return `<div class="related">
${items.map((x) => `      <a href="${x[0]}"><b>${x[1]}</b>${x[2]}</a>`).join("\n")}
    </div>
`;
}

const ARTICLES = [];

// ═══ 1. wecom-ai-kefu-bot ═══════════════════════════════
ARTICLES.push({
  slug: "wecom-ai-kefu-bot",
  title: "企业微信AI客服怎么开通？官方接口路线与三条路线对比(2026) | 微客AI助手",
  desc: "企业微信做 AI 客服的官方正路是「微信客服」+API 接管: 客户从视频号/小程序/网页/二维码进来, AI 3 秒自动回复, 扫码即可开通。好友单聊为什么没有官方接口、第三方外挂插件的风险、三条路线对比表, 这篇讲清。",
  keywords: "企业微信AI客服,企业微信智能客服,企微机器人,企业微信自动回复开通,微信客服AI,企微AI接入",
  eyebrow: "企业微信",
  h1: "企业微信AI客服怎么开通？官方接口路线与三条路线对比",
  readMin: 8,
  body: `
    <p>先说结论: <b>企业微信做 AI 客服, 官方正路只有一条 —— 「微信客服」+ API 接管</b>。客户从视频号、小程序、公众号、网页、二维码任何入口发起咨询, 企业通过官方开放接口让 AI 自动应答, 全程合规。而很多人想做的"企微好友单聊自动回复", 官方根本没有开放接口; 市面上声称能做的第三方插件, 全部踩在协议外挂的灰区。三条路线的边界和开通步骤, 这篇一次讲清。</p>

    <h2><span class="num">1</span>先分清: 企业微信里的三个"客服入口"</h2>
    <p>同一个企业微信, 对外的接待口子有三个, 能不能上 AI 完全不同:</p>
    <table>
      <tr><th>入口</th><th>客户怎么进来</th><th>AI 能否官方接管</th></tr>
      <tr><td><b>微信客服</b></td><td>视频号、小程序、公众号菜单、官网按钮、二维码, 扫码即聊、不用加好友</td><td><b>能</b> —— 官方开放全量 API(收消息/发消息/分配会话)</td></tr>
      <tr><td>企微好友单聊</td><td>客户添加员工为企业微信好友</td><td>无官方接口, 只有只读的会话存档; 自动回复只能靠第三方外挂(有封号风险)</td></tr>
      <tr><td>企微客户群</td><td>客户进群</td><td>部分能 —— 官方群机器人可推通知, 智能答疑能力有限</td></tr>
    </table>
    <div class="verdict"><b>一句话:</b> 想让 AI 无人值守自动回复, 就把咨询入口建在「微信客服」上; 好友关系留给人工跟进和成交后的客户运营, 别指望在好友单聊上合规地跑 AI。</div>

    <h2><span class="num">2</span>官方路线怎么开通: 三步, 全程不用写代码</h2>
    <p>以<a href="/microai/" style="text-decoration:underline">微客AI助手</a>的企业微信接入为例(2026 年 10 月已上线), 全程是"扫码 + 配知识库"两件事:</p>
    <div class="step-box">
      <p>① <b>控制台点「企业微信·扫码开通」</b>, 用企业微信管理员扫码授权 —— 系统自动完成应用创建、接口接管、回调绑定, 你不需要去开发者后台填任何参数; ② <b>上传知识库</b>: 价目表、产品说明、售后政策, Excel/Word/PDF/截图都行, AI 拆成原子事实卡逐条入库; ③ <b>把微信客服入口挂出去</b>: 视频号主页、公众号菜单、官网按钮、门店二维码, 客户进来即触发 AI 3 秒回复。需要人工时, 客户发「人工」自动收到企业微信名片二维码, 长按即加到员工企微。</p>
    </div>
    <p>如果你是企业微信服务商或有开发团队, 也可以走原生 API 自建: 微信客服的收发消息、会话分配、客服账号管理都是公开文档接口, 用"企业应用代开发"模板授权即可 —— 这正是微客AI云端走的同一条官方通道, 区别只在你自己维护还是用现成产品。</p>

    <h2><span class="num">3</span>三条路线对比: 合规性、自动化、人力</h2>
    <table>
      <tr><th>路线</th><th>合规</th><th>自动化程度</th><th>适合谁</th></tr>
      <tr><td>微信客服 + AI(官方 API)</td><td>官方开放接口, 完全合规</td><td>全自动, 3 秒响应, 7×24</td><td>有陌生咨询流量的所有商家</td></tr>
      <tr><td>企微原生工具(群机器人/关键词)</td><td>官方功能</td><td>半自动, 规则式</td><td>已有企微群、只需通知与简单答疑</td></tr>
      <tr><td>第三方外挂插件代聊好友单聊</td><td>协议外挂, 灰色</td><td>标榜全自动</td><td>不建议 —— 封号风险由你的企微资产承担</td></tr>
    </table>

    <h2>企业微信 AI 客服的 4 个常见疑问</h2>
    <h3>企微好友单聊真的没法自动回复吗?</h3>
    <p>官方层面没有开放发送接口, 这是产品边界不是技术门槛。会话存档只能"看"不能"替你回"。任何绕过的方案都意味着第三方持有你的登录态, 风险自担。</p>
    <h3>微信客服的 AI 回复, 客户侧体验如何?</h3>
    <p>客户在微信里进会话, 3 秒内收到回复, 界面显示的是你的企业名称。答不上来的问题可以引导留言或转人工(自动发员工企微二维码), 客户感知是"客服很快但知道分寸"。</p>
    <h3>已有公众号自动回复, 重复吗?</h3>
    <p>不重复, 是互补: 公众号承接"关注你的粉丝", 微信客服承接"各处进来咨询的陌生人"。两个渠道可以接同一套知识库, 答案口径一致。</p>
    <h3>费用怎么算?</h3>
    <p>微客AI体验版免费 7 天含 500 条; 标准版月卡 68 元(2800 条/月)起, 加油包 19.8 元 700 条。企业微信接入本身不额外收费, 详见<a href="/microai/faq/" style="text-decoration:underline">常见问题</a>。</p>
`,
  related: [
    ["/microai/articles/wecom-auto-reply-guide/", "官方能力汇总", "企业微信自动回复设置教程(群/关键词/下班后)"],
    ["/microai/articles/wechat-kf-ai-reception/", "入口篇", "微信客服 AI 接待: 视频号/小程序/网页全接管"],
    ["/microai/articles/qiwei-or-weixin-for-kefu/", "选型", "做客服用企业微信还是个人微信"],
    ["/microai/features/", "功能详解", "9 项核心能力与深度定制"],
  ],
});

// ═══ 2. wechat-kf-ai-reception ══════════════════════════
ARTICLES.push({
  slug: "wechat-kf-ai-reception",
  title: "微信客服 AI 自动回复: 视频号/小程序/官网咨询一个后台全接管 | 微客AI助手",
  desc: "微信客服是腾讯官方的企业客服系统: 客户从视频号、小程序、公众号、官网、二维码进来都不用加好友, 官方开放 API 让 AI 3 秒自动回复。各入口接入方法、适合场景与开通步骤详解。",
  keywords: "微信客服AI自动回复,视频号客服,小程序客服机器人,微信客服接入,官网在线客服,企业在线客服系统",
  eyebrow: "微信客服",
  h1: "微信客服 AI 自动回复: 视频号/小程序/官网咨询一个后台全接管",
  readMin: 7,
  body: `
    <p>很多商家有四个咨询入口、四套客服工具: 视频号私信一个、小程序客服一个、官网浮窗一个、门店二维码一个, 人却只有一个。腾讯官方给的解法叫<b>「微信客服」</b> —— 企业级客服账号, 客户从任何入口进来都汇到同一个会话后台, 而且<b>官方开放 API, 允许 AI 全自动接管收发</b>。这篇讲清它是什么、各入口怎么接、AI 怎么 3 秒接住咨询。</p>

    <h2><span class="num">1</span>微信客服和个人微信做客服, 差在哪</h2>
    <table>
      <tr><th>维度</th><th>微信客服</th><th>个人微信</th></tr>
      <tr><td>客户门槛</td><td>点开即聊, 不用加好友</td><td>要发申请、等通过</td></tr>
      <tr><td>官方 AI 接口</td><td>有, 收发/分配/接待全开放</td><td>无(桌面方案之外)</td></tr>
      <tr><td>对话侧显示</td><td>企业名称(认证主体)</td><td>个人昵称</td></tr>
      <tr><td>人员流动</td><td>客服账号属于企业, 离职无缝交接</td><td>客户资源锁在个人号</td></tr>
      <tr><td>入口承载</td><td>视频号/小程序/公众号/网页/二维码</td><td>二维码、群</td></tr>
    </table>

    <h2><span class="num">2</span>五个入口分别怎么接</h2>
    <p>开通一个微信客服账号后, 各入口都是"挂链接/挂二维码"的体力活: <b>视频号</b>主页与直播间挂客服链接; <b>小程序</b>在客服按钮上配客服链接跳转; <b>公众号</b>菜单栏挂入口; <b>官网</b>放"在线咨询"按钮或浮窗; <b>线下</b>物料印二维码。所有入口的会话汇到同一后台, 客户不会因为入口不同被重复接待。</p>
    <div class="verdict"><b>关键点:</b> 入口越多, 人工越顾不过来 —— 这正是 AI 接管的价值所在。接入 AI 后, 每个入口的咨询都在 3 秒内被应答, 人工只处理 AI 标记的投诉、退款、大额砍价。</div>

    <h2><span class="num">3</span>AI 接入三步: 扫码、喂资料、上线</h2>
    <div class="step-box">
      <p>① <b>扫码开通</b>: 微客AI控制台点「企业微信·扫码开通」, 企业微信管理员扫一下, 接管与回调全部自动完成; ② <b>喂知识库</b>: 价目表、产品参数、售后政策传进去, AI 拆成事实卡逐条核对入库, 报错价从机制上拦截; ③ <b>设转人工</b>: 客户发「人工」自动收到员工企业微信二维码, 深谈成交交给人工。此后 AI 7×24 值守, 电脑不用开机 —— 微信客服走云端通道, 这点和桌面方案不同。</p>
    </div>

    <h2><span class="num">4</span>哪些场景最值得先上</h2>
    <table>
      <tr><th>场景</th><th>AI 接管前</th><th>接管后</th></tr>
      <tr><td>下班后/节假日咨询</td><td>次日回, 早已流失</td><td>3 秒应答, 留住线索</td></tr>
      <tr><td>直播/活动咨询潮</td><td>消息爆入口, 大量未回</td><td>并发秒回, 不漏人</td></tr>
      <tr><td>多平台分散咨询</td><td>四个入口四个群, 漏看</td><td>一个后台统一应答</td></tr>
      <tr><td>重复问题轰炸</td><td>人反复打字</td><td>知识库直答, 人工只接疑难</td></tr>
    </table>

    <h2>微信客服接入的 4 个常见疑问</h2>
    <h3>客户聊着聊着要加微信好友怎么办?</h3>
    <p>标准打法是"升级服务": AI 自动发员工的企业微信名片二维码, 客户长按识别即加, 前面 AI 接待、后面人工成交, 两段衔接顺滑。微客AI已内置这条转接链路。</p>
    <h3>和公众号自动回复冲突吗?</h3>
    <p>不冲突。公众号服务关注你的粉丝, 微信客服服务各处进来的咨询者, 可以共用同一套知识库, 口径一致。两个都能在微客AI控制台开通。</p>
    <h3>回答质量怎么保证?</h3>
    <p>答案全部锚定你上传的知识库, 系统做事实卡校验, 对不上不让发; 没把握的问题引导留言, 不硬编。</p>
    <h3>怎么开始?</h3>
    <p><a href="/microai/#download" style="text-decoration:underline">下载微客AI助手</a>注册后, 控制台里分别点「微信公众号」和「企业微信·扫码开通」即可, 7 天免费试用含 500 条额度。</p>
`,
  related: [
    ["/microai/articles/wecom-ai-kefu-bot/", "官方路线", "企业微信AI客服怎么开通"],
    ["/microai/articles/wechat-gzh-auto-reply-guide/", "公众号教程", "公众号 AI 自动回复开通保姆级教程"],
    ["/microai/articles/wecom-welcome-templates/", "话术库", "企业微信欢迎语与自动回复话术 30 句"],
    ["/microai/faq/", "常见问题", "额度、计费与安全"],
  ],
});

// ═══ 3. gzh-keyword-vs-ai ═══════════════════════════════
ARTICLES.push({
  slug: "gzh-keyword-vs-ai",
  title: "公众号关键词自动回复 vs AI 自动回复: 差在哪、怎么无缝升级 | 微客AI助手",
  desc: "公众号关键词自动回复靠你预先猜问题, AI 自动回复靠现场理解问题。四个天花板、升级三步、以及启用 AI 后原生自动回复会失效的官方规则, 一篇讲清怎么平滑切换。",
  keywords: "公众号关键词自动回复,公众号AI自动回复,公众号智能回复,微信公众号自动回复升级,公众号客服机器人",
  eyebrow: "公众号",
  h1: "公众号关键词自动回复 vs AI 自动回复: 差在哪、怎么无缝升级",
  readMin: 7,
  body: `
    <p>几乎每个公众号都配过<b>关键词自动回复</b>: 粉丝发"价格"回价目表, 发"地址"回定位。它免费、直给, 但你很快会遇到天花板 —— 粉丝问"你们家的招牌套餐几个人吃", 规则沉默了。AI 自动回复补的就是这一段。两者差在哪、老号怎么无缝切换, 这篇说透。</p>

    <h2><span class="num">1</span>关键词自动回复是怎么工作的</h2>
    <p>逻辑是"你预先猜问题": 后台建一条规则 → 设关键词(全匹配/半匹配) → 绑一条固定回复。粉丝消息命中关键词, 就原样吐出那条回复。它有三个与生俱来的限制: <b>规则要一条条手工配</b>, 覆盖率等于你的想象力; <b>只支持固定句式</b>, 不能根据问法变化组织语言; <b>没有上下文</b>, 粉丝连问两句它就对不上。</p>

    <h2><span class="num">2</span>四个天花板</h2>
    <table>
      <tr><th>天花板</th><th>实际发生的场景</th></tr>
      <tr><td>长尾问法命中不了</td><td>"多少钱""怎么卖""能优惠吗"是同一个问题, 你得配 N 条规则, 还漏</td></tr>
      <tr><td>一问一答死板</td><td>客户连问"还有货吗→多少钱→能发顺丰吗", 规则答不到第二句</td></tr>
      <tr><td>维护成本高</td><td>上新品/换价格要回头改规则, 大多数号半年没更新</td></tr>
      <tr><td>夜间与高峰</td><td>规则之外的问题依然无人应答, 流失照旧</td></tr>
    </table>

    <h2><span class="num">3</span>AI 自动回复补的是什么</h2>
    <p>AI 把"猜问题"变成"听懂问题": 粉丝换任何说法, 只要意思落在你上传的知识库里, 就能给出锚定事实的回答(价格、规格、政策与资料一致, 对不上系统打回); 支持多轮追问; 7×24 在线; 答不了的引导留言或转人工。更重要的是<b>维护方式变了</b>: 你只维护一份知识库(价目表/产品文档), 而不是一堆关键词规则。</p>

    <h2><span class="num">4</span>升级三步与一条官方规则</h2>
    <div class="step-box">
      <p>① <b>开通 AI</b>: 按<a href="/microai/articles/wechat-gzh-auto-reply-guide/" style="text-decoration:underline">公众号 AI 开通教程</a>四步接入(公众号是云端值守, 电脑关机也回复); ② <b>知识库覆盖原规则</b>: 把每条关键词回复的内容录进知识库, AI 全量接管; ③ <b>灰度验证</b>: 先只用真客户问题试跑几天, 回复质量稳了再放全量。</p>
    </div>
    <div class="verdict"><b>官方规则要注意:</b> 公众号启用开发者消息推送后, 后台原生"关键词自动回复"与"自定义菜单的自动回复"会失效 —— 这是微信的机制, 不是故障。切换前把规则内容搬进知识库, 菜单改为链接跳转, 体验不会倒退。</div>

    <h2>切换前大家最担心的 4 个问题</h2>
    <h3>AI 会不会乱回答?</h3>
    <p>答案锚定知识库事实卡, 引用必须与资料一致; 没把握的引导留言, 不硬编。人设也由你定: 语气、长短、是否用表情。</p>
    <h3>订阅号(个人)也能用吗?</h3>
    <p>能。个人订阅号完成开发者接入即可, 公众号路是云端值守, 与账号主体类型无关。</p>
    <h3>粉丝会发现是 AI 吗?</h3>
    <p>回复按你的人设组织、拆条发送, 节奏贴近真人; 客户感知是"客服回得又快又准"。</p>
    <h3>费用与额度?</h3>
    <p>7 天免费试用含 500 条; 标准版月卡 68 元(2800 条/月)起, 详见<a href="/microai/faq/" style="text-decoration:underline">常见问题</a>。</p>
`,
  related: [
    ["/microai/articles/wechat-gzh-auto-reply-guide/", "开通教程", "公众号 AI 自动回复四步开通"],
    ["/microai/articles/wechat-kf-ai-reception/", "入口篇", "微信客服 AI 接待: 视频号/小程序/官网"],
    ["/microai/articles/wecom-ai-kefu-bot/", "企业微信", "企业微信AI客服怎么开通"],
    ["/microai/articles/weixin-auto-reply-setup/", "个人号", "微信自动回复怎么设置(桌面方案)"],
  ],
});

// ═══ 4. wecom-welcome-templates ═════════════════════════
ARTICLES.push({
  slug: "wecom-welcome-templates",
  title: "企业微信欢迎语与自动回复话术模板 30 句(直接抄) | 微客AI助手",
  desc: "企微欢迎语三要素与 30 句可直接套用的话术模板: 通用欢迎、售前咨询、售后、转人工、夜间、活动 6 类; 以及话术模板的天花板 —— 用 AI+知识库接管变体问法的方法。",
  keywords: "企业微信欢迎语,企微自动回复话术,企微话术模板,企业微信客服话术,加微欢迎语,微信客服话术",
  eyebrow: "话术库",
  h1: "企业微信欢迎语与自动回复话术模板 30 句(直接抄)",
  readMin: 8,
  body: `
    <p>欢迎语是客户加你后的第一句话, 决定他"接着聊"还是"已读走人"。好的欢迎语只做三件事: <b>秒回</b>(3 秒内)、<b>报身份</b>(你是谁/能帮什么)、<b>给指引</b>(让客户迈出下一步)。下面 30 句按场景分类, 括号里是要替换的变量, 直接抄。</p>

    <h2><span class="num">1</span>通用欢迎(6 句)</h2>
    <p>1. 您好，我是（公司名）客服（小X）。产品咨询、报价、售后都可以直接发我，看到马上回。<br>
    2. 欢迎您！发"1"看价目表，发"2"看案例，其他问题直接打字就行。<br>
    3. 您好～这里是（品牌名）官方客服，请问是想了解（主营产品/服务）吗？<br>
    4. 感谢添加！您想咨询哪款产品？发名称或图给我，我给您详细资料和报价。<br>
    5. 您好，客服在线时间 9:00-21:00，其他时间留言，上线第一时间回复您。<br>
    6. 您好！为帮您更快解决问题，请问是个人使用还是企业采购？</p>

    <h2><span class="num">2</span>售前咨询(6 句)</h2>
    <p>7. 这款有（A/B）两个版本，区别是（一句话），您主要用在什么场景？我帮您选。<br>
    8. 报价发您了～量大的话有阶梯价，告诉我数量我再申请。<br>
    9. 现在下单（赠品/活动）还在，需要我帮您留一份吗？<br>
    10. 您发的图我看了，（一句话判断），建议选（型号），理由发您。<br>
    11. 可以先试用：发您试用链接，满意再聊购买。<br>
    12. 您对比的这两款，核心差异就一条：（一句话），按您的需求选（结论）就好。</p>

    <h2><span class="num">3</span>售后与跟进(6 句)</h2>
    <p>13. 收到您的反馈了，麻烦补一张（照片/订单号），我马上核实处理。<br>
    14. 您的问题我升级给技术同事了，2 小时内给您答复，不会石沉大海。<br>
    15. 退货流程发您，按步骤走即可，运费（谁承担）我都写里面了。<br>
    16. 您购买的产品保修期到（日期），到期前我会提醒您续保。<br>
    17. 上次说的（事项）今天有进展了，跟您同步一下～<br>
    18. 客户节活动开始了，老客户专属（权益），给您留了名额。</p>

    <h2><span class="num">4</span>转人工与兜底(6 句)</h2>
    <p>19. 这个问题需要同事协助，这是他的企业微信名片，添加后直接说明来意即可。<br>
    20. 您的需求比较特殊，我让负责人（工位/电话/名片）直接联系您，方便约个时间吗？<br>
    21. 抱歉，这个问题我需要核实，半小时内给您准信，不猜着答。<br>
    22. 投诉和建议我都如实记录了，会有主管跟进，这是对您负责。<br>
    23. 大额采购有专属折扣，我请销售同事对接，您方便留个联系方式吗？<br>
    24. 您说的这个功能目前没有，但（替代方案）可以实现同样效果。</p>

    <h2><span class="num">5</span>夜间与自动应答(6 句)</h2>
    <p>25. 现在是非在线时间，您的消息我已收到，明早 9:00 第一时间回复。<br>
    26. 急事请发"加急"+问题，值班同事会处理；一般问题留言即可。<br>
    27. 常见问题可以先看这里：（链接），大概率马上有答案。<br>
    28. 您咨询的（产品）资料包发您，先了解着，在线后细聊。<br>
    29. 周末咨询量大，回复慢请见谅，按顺序一一回复不漏人。<br>
    30. 消息已收到（自动回复），人工在线后继续为您服务。</p>

    <h2><span class="num">6</span>话术模板的天花板与下一步</h2>
    <div class="verdict"><b>实话:</b> 模板只能覆盖"你预想到的问法"。客户的真实问题千变万化, 换个说法模板就接不住 —— 这正是<a href="/microai/articles/wecom-ai-kefu-bot/" style="text-decoration:underline">企业微信AI客服</a>的价值: 把这 30 句的场景知识库化, AI 现场组织语言, 3 秒应答, 变体问法也能答; 需要人工时自动发名片二维码转接。模板管标准动作, AI 管千变万化, 两者叠加才是完整解。</div>
    <p>落地顺序建议: 先把欢迎语和 20 个最高频问题配好(模板即可), 再接 AI 接管长尾, 最后按对话记录持续补知识库 —— 这条顺序投入最小、见效最快。</p>
`,
  related: [
    ["/microai/articles/wecom-ai-kefu-bot/", "官方路线", "企业微信AI客服怎么开通"],
    ["/microai/articles/weixin-kefu-reply-templates/", "个人微信版", "客服话术模板 30 句"],
    ["/microai/articles/qiwei-or-weixin-for-kefu/", "选型", "做客服用企业微信还是个人微信"],
    ["/microai/#download", "立即试用", "7 天免费体验 AI 自动回复"],
  ],
});

// ═══ 5. qiwei-or-weixin-for-kefu ════════════════════════
ARTICLES.push({
  slug: "qiwei-or-weixin-for-kefu",
  title: "做客服用企业微信还是个人微信？2026 选型对比与三种组合打法 | 微客AI助手",
  desc: "企业微信显示认证公司名更专业、有官方AI接口; 个人微信亲和、客户基础大。四个硬差异、专业感真相、三种主流组合打法与迁移建议, 帮你一次选对客服阵地。",
  keywords: "企业微信客服和个人微信客服区别,做客服用企业微信还是微信,企业微信专业吗,客服用哪个微信,企微个人微信选型",
  eyebrow: "选型",
  h1: "做客服用企业微信还是个人微信？2026 选型对比与三种组合打法",
  readMin: 7,
  body: `
    <p>这是商家问得最多的问题之一。先给结论: <b>两者不是二选一, 而是分工</b> —— 陌生咨询的第一触点交给「企业微信·微信客服」(AI 3 秒接待), 深谈成交交给人工企微或个人微信。至于"专业感"和"客户接受度"到底差多少, 下面用事实拆开看。</p>

    <h2><span class="num">1</span>专业感的真相</h2>
    <p>企业微信在客户微信里显示的是<b>认证后的公司名 + 员工实名</b>, 对陌生客户而言, "跟一家有实名认证的公司做生意"天然比"加一个网名奇怪的私人号"放心; 客服会话同样显示企业主体。个人微信的优势在<b>亲和力与既有关系链</b> —— 老客户、熟人转介绍、微商型生意, 私人号的打开率依然最好。所以"哪个专业"取决于客户是谁: 陌生人吃认证, 熟人吃关系。</p>

    <h2><span class="num">2</span>四个硬差异(与营销话术无关的事实)</h2>
    <table>
      <tr><th>维度</th><th>企业微信</th><th>个人微信</th></tr>
      <tr><td>好友上限</td><td>单个员工有上限(认证企业更高), 企业总量大</td><td>5000 左右, 满了要删人</td></tr>
      <tr><td>添加动作</td><td>微信客服扫码即聊, 无需加好友</td><td>必须发申请等通过</td></tr>
      <tr><td>AI 自动化</td><td>微信客服有官方 API, AI 全自动合规接管</td><td>无官方接口, 桌面助手白名单方案</td></tr>
      <tr><td>客户资产</td><td>属于企业, 员工离职可继承</td><td>锁在个人号, 走人即带走</td></tr>
    </table>

    <h2><span class="num">3</span>三种主流组合打法</h2>
    <div class="step-box">
      <p>① <b>标准打法(推荐)</b>: 微信客服做全渠道咨询入口(AI 接管, 3 秒应答) → 客户要人工时发员工企微名片 → 深谈、售后、复购在企微完成。全程公司资产、合规、无人值守。② <b>私域打法</b>: 企微好友做客户池(朋友圈、标签、群运营), 微信客服做售前分流; 适合复购型生意。③ <b>个人号打法</b>: 高客单、强关系生意(定制、服务型), 个人微信+桌面 AI 助手(白名单接管、账号安全边界清晰), 客户不见外。</p>
    </div>

    <h2><span class="num">4</span>客户体验差异的真实体感</h2>
    <p>陌生客户点开微信客服: 不用加好友, 问完就走, 3 秒有人理 —— 咨询门槛最低, 流失最少。加企微好友: 多一步确认, 换来的是长期触达能力(朋友圈/群/标签)。加个人微信: 亲和但"生人感"最重, 且账号资产风险高。经验法则: <b>咨询流量越大、越陌生, 越该用微信客服; 关系越深、复购越多, 越值得把客户沉淀到企微或私号</b>。</p>

    <h2>选型常见的 4 个疑问</h2>
    <h3>客户不愿意加企业微信怎么办?</h3>
    <p>微信客服入口根本不需要"加" —— 扫码即聊, 这个心理门槛和点开一个网页一样低。深谈阶段再给名片, 接受度远高于第一句话就求加好友。</p>
    <h3>已有个人号客服, 怎么平滑过渡?</h3>
    <p>不用二选一: 个人号继续服务存量客户(可上<a href="/microai/articles/weixin-auto-reply-setup/" style="text-decoration:underline">桌面 AI 助手</a>减压), 新流量全部导向微信客服, 自然迁移。</p>
    <h3>两个阵地要养两套话术吗?</h3>
    <p>知识库一套即可: 微信客服、公众号、桌面方案的 AI 都读同一份资料, 口径天然一致。</p>
    <h3>成本差多少?</h3>
    <p>企业微信本身免费; AI 侧微客AI标准版月卡 68 元(2800 条/月)起, 7 天免费试用含 500 条, 详见<a href="/microai/faq/" style="text-decoration:underline">常见问题</a>。</p>
`,
  related: [
    ["/microai/articles/wecom-ai-kefu-bot/", "官方路线", "企业微信AI客服怎么开通"],
    ["/microai/articles/wechat-kf-ai-reception/", "入口篇", "微信客服 AI 接待全渠道接管"],
    ["/microai/articles/wecom-welcome-templates/", "话术库", "企微欢迎语与话术模板 30 句"],
    ["/microai/articles/weixin-auto-reply-setup/", "个人号", "微信自动回复怎么设置(桌面方案)"],
  ],
});

// ── 生成引擎 ─────────────────────────────────────────────
const OUT_DIR = path.join(__dirname, "articles");
let src = fs.readFileSync(SRC, "utf8");

for (const a of ARTICLES) {
  let s = src;
  const meta = [
    [/<!--[\s\S]*?-->/g, ""],
    [/<title>[^<]*<\/title>/, `<title>${a.title}</title>`],
    [/<meta name="description" content="[^"]*">/, `<meta name="description" content="${a.desc}">`],
    [/<meta name="keywords" content="[^"]*">/, `<meta name="keywords" content="${a.keywords}">`],
    [/articles\/weixin-auto-reply-setup\//g, `articles/${a.slug}/`],
    [/<meta property="og:title" content="[^"]*">/, `<meta property="og:title" content="${a.h1}">`],
    [/<meta property="og:description" content="[^"]*">/, `<meta property="og:description" content="${a.desc.slice(0, 80)}…">`],
    [/<meta property="article:published_time" content="[^"]*">/, `<meta property="article:published_time" content="${DATE}">`],
    [/<meta property="article:modified_time" content="[^"]*">/, `<meta property="article:modified_time" content="${DATE}">`],
    [/"headline": "[^"]*"/, `"headline": "${a.h1}"`],
    [/"description": "[^"]*"/, `"description": "${a.desc.slice(0, 120)}"`],
    [/"datePublished": "[^"]*"/, `"datePublished": "${DATE}"`],
    [/"dateModified": "[^"]*"/, `"dateModified": "${DATE}"`],
    [/"name": "微信自动回复怎么设置", "item": "([^"]*)"/, `"name": "${a.h1.slice(0, 40)}", "item": "$1"`],
  ];
  for (const [re, to] of meta) s = s.replace(re, to);

  const body = hero(a.eyebrow, a.h1, a.readMin) + "\n" + a.body + "\n" +
    related(a.related) + "\n    \n    " + cta() + FOOT;
  s = s.replace(/<header class="hero">[\s\S]*?<\/article>/, function () { return body; });

  const dir = path.join(OUT_DIR, a.slug);
  fs.mkdirSync(dir, { recursive: true });
  fs.writeFileSync(path.join(dir, "index.html"), s);
  console.log("OK", a.slug, s.length, "bytes");
}
console.log(`done: ${ARTICLES.length} articles`);

