#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""从现有百科模板抽取 CSS/Nav/Footer, 生成两篇 SEO 文章。
用法: python gen_seo_articles.py <模板html> <输出根dir>
"""
import sys, os, re

tpl_path, out_root = sys.argv[1], sys.argv[2]
with open(tpl_path, encoding="utf-8") as f:
    lines = f.read().split("\n")

def seg(a, b):  # 1-based inclusive
    return "\n".join(lines[a-1:b])

CSS = seg(27, 773)           # <style> ... </style>
NAV = seg(904, 927)          # <!-- Nav --> ... </nav>
FOOTER = seg(1018, len(lines))  # <!-- Footer --> ... </html>
FOOTER = FOOTER.replace("个人微信与企业微信双端 AI 自动回复", "微信生态多场景 AI 智能客服")  # 12-02 隐晦化

TAIL = """
<script src="/microai/tr.js" defer></script>
<script>
var _hmt = _hmt || [];
(function () {
  var hm = document.createElement("script");
  hm.src = "https://hm.baidu.com/hm.js?98820563ff9380edbd615449ab119c93";
  var s = document.getElementsByTagName("script")[0];
  s.parentNode.insertBefore(hm, s);
})();
</script>
<script>
(function () {
  var bp = document.createElement("script");
  bp.src = "https://zz.bdstatic.com/linksubmit/push.js";
  var s = document.getElementsByTagName("script")[0];
  s.parentNode.insertBefore(bp, s);
})();
</script>
</body>
</html>
"""

# Footer 段本身已含统计脚本吗? 模板 footer 1018 起到末尾包含 tr.js 等; 去重处理:
if "tr.js" in FOOTER:
    TAIL = ""

def head(title, desc, keywords, canonical, og_title, og_desc, published, modified, faqs, breadcrumb_name):
    faq_items = "\n".join(
        '        { "@type": "Question", "name": "%s", "acceptedAnswer": { "@type": "Answer", "text": "%s" } }%s'
        % (q, a, ("," if i < len(faqs)-1 else ""))
        for i, (q, a) in enumerate(faqs)
    )
    return f"""<!DOCTYPE html>
<html lang="zh-CN">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<title>{title}</title>
    <meta name="description" content="{desc}">
    <meta name="keywords" content="{keywords}">
    <meta name="robots" content="index,follow,max-image-preview:large">
    <link rel="canonical" href="https://dingdang.asia/microai/articles/{canonical}/">
    <link rel="icon" type="image/png" sizes="32x32" href="../../assets/logo-32.png">
    <link rel="icon" type="image/x-icon" href="../../favicon.ico">
    <link rel="apple-touch-icon" sizes="180x180" href="../../assets/logo-180.png">
    <meta name="theme-color" content="#0D9488">
    <meta property="og:type" content="article">
    <meta property="og:site_name" content="微客AI助手">
    <meta property="og:title" content="{og_title}">
    <meta property="og:description" content="{og_desc}">
    <meta property="og:url" content="https://dingdang.asia/microai/articles/{canonical}/">
    <meta property="og:image" content="https://dingdang.asia/microai/og-image.png">
    <meta property="og:image:width" content="1200">
    <meta property="og:image:height" content="630">
    <meta property="og:image:alt" content="微客AI助手 — 桌面 AI 自动回复软件">
    <meta property="article:published_time" content="{published}">
    <meta property="article:modified_time" content="{modified}">
    <meta name="twitter:card" content="summary_large_image">
{CSS}
    <script type="application/ld+json">
    {{
      "@context": "https://schema.org",
      "@type": "FAQPage",
      "inLanguage": "zh-CN",
      "name": "{og_title}",
      "mainEntity": [
{faq_items}
      ]
    }}
    </script>
    <script type="application/ld+json">
    {{
      "@context": "https://schema.org",
      "@type": "BreadcrumbList",
      "itemListElement": [
        {{ "@type": "ListItem", "position": 1, "name": "微客AI助手首页", "item": "https://dingdang.asia/microai/" }},
        {{ "@type": "ListItem", "position": 2, "name": "文章目录", "item": "https://dingdang.asia/microai/articles/" }},
        {{ "@type": "ListItem", "position": 3, "name": "{breadcrumb_name}", "item": "https://dingdang.asia/microai/articles/{canonical}/" }}
      ]
    }}
    </script>

</head>
<body>

{NAV}
"""

def build(head_html, hero_html, body_html):
    return head_html + "\n" + hero_html + "\n" + body_html + "\n" + FOOTER + "\n" + TAIL

# ============ 文章 A: 微信自动回复机器人 ============
art_a = dict(
    canonical="weixin-auto-reply-bot-pick",
    title="微信自动回复机器人怎么弄？2026 软件选择与免费下载指南 | 微客AI助手",
    desc="微信自动回复机器人怎么弄？2026 年最省事的做法是在 Windows 电脑装桌面 AI 助手：白名单选会话、上传价目表、选人设、点开始，十几分钟就能让机器人按你的知识库秒回客户。本文讲清机器人怎么选、免费版能用吗、怎么下载安装，附 4 个避坑点。",
    keywords="微信自动回复机器人,微信自动回复机器人怎么弄,微信自动回复机器人软件有哪些,微信ai自动回复机器人,微信自动回复免费下载,微信自动回复软件",
    og_title="微信自动回复机器人怎么弄？2026 软件选择与免费下载指南",
    og_desc="白名单选会话、上传价目表、选人设、点开始，十几分钟搭好微信自动回复机器人。讲清机器人怎么选、免费版能用吗、怎么下载。",
    published="2026-12-02", modified="2026-12-02",
    breadcrumb_name="微信自动回复机器人怎么弄",
    faqs=[
        ("微信自动回复机器人怎么弄？", "在 Windows 电脑安装桌面 AI 助手，把要接待的会话加入白名单，上传价目表或资料让 AI 学报价，选好回复风格，点开始即可。全程约十几分钟，无需企业版接口。"),
        ("微信有官方的自动回复机器人吗？", "个人聊天账号没有官方自动回复开关。可行路径是电脑端桌面助手：识别新消息、按你的知识库生成回复、用键盘打进去发出，效果等同你亲手打字。"),
        ("微信自动回复机器人免费吗？", "可以先用永久免费层，每天 30 条回复额度，注册即用、不绑卡。额度不够再按需升级月卡或买加油包，不合适不花钱。"),
        ("自动回复机器人会不会封号？", "选择只做屏幕识别和标准界面消息通道、不碰内部协议、默认严格白名单的软件，并控制发送频率、不群发，可显著降低风险。任何工具都不承诺零风险。"),
    ],
)
hero_a = """<header class="page-hero">
  <div class="container">
    <div class="crumb"><a href="../../index.html">首页</a> › <a href="../../articles/">全部文章</a> › <span>机器人选型</span></div>
    <div class="eyebrow"><i>02</i> 机器人选型</div>
    <h1>微信自动回复机器人怎么弄？<span class="grad">2026 软件选择与免费下载</span></h1>
    <p class="lede">微信自动回复机器人怎么弄？2026 年最省事的做法是在 Windows 电脑装一个桌面 AI 助手：白名单选会话 → 上传价目表 → 选人设 → 点开始，十几分钟就能让机器人按你的知识库秒回客户。本文讲清机器人怎么选、免费版能不能用、怎么下载安装，并附上 4 个避坑点。</p>
    <div class="actions">
      <a href="../../index.html#download" class="btn btn-primary btn-lg">免费下载（Windows）</a>
      <a href="../../articles/weixin-auto-reply-setup/" class="btn btn-ghost btn-lg">看分步设置教程</a>
    </div>
    <p class="meta">微客AI团队 · 2026-12-02 · 阅读约 6 分钟 · Windows 10 / 11 · 约 38 MB · 注册即用永久免费层，不绑卡</p>
  </div>
</header>

<section class="section">
  <div class="container">
    <div class="prose">
      <p>先说结论: 想要一个真正能替你回客户消息的微信自动回复机器人, 2026 年最现实的路线是<strong>电脑端桌面 AI 助手</strong>。它不是去改软件、也不碰内部协议, 而是像人一样"看着"聊天窗口: 来了新消息, 按你上传的资料生成回复, 再用标准输入方式打进去发出去。对你和客户来说, 和亲手打字没有区别。</p>
      <p>至于"微信自带的自动回复机器人", 个人聊天账号到今天也没有官方开关; 企业侧虽有一些官方能力, 但那是另一条路线, 本文聚焦个人号卖家和中小商家最常用的桌面助手方案。</p>

      <h2>一、微信自动回复机器人, 常见就这三类</h2>
      <p>搜索"微信自动回复机器人软件有哪些", 结果大致分三派, 先分清再选:</p>
      <ul>
        <li><strong>官方/半官方能力</strong>: 稳定但自由度低, 适合只需要简单自动应答的场景。</li>
        <li><strong>协议类机器人</strong>: 走非公开接口, 自由度看似高, 但风控风险和维护成本都高, 不推荐给正经做生意的人。</li>
        <li><strong>桌面 AI 助手</strong>: 只做屏幕识别和标准界面消息通道, 配好知识库就能按你的资料精准回复, 上手快、风险可控 —— 这是本文推荐给中小商家的一类。</li>
      </ul>

      <h2>二、好机器人看四点, 别只看"能自动回"</h2>
      <p>同样宣称"自动回复", 差别很大。选的时候盯住这四点:</p>
      <ul>
        <li><strong>能不能按你的资料报价</strong>: 上传价目表后, 客户问"XX 多少钱"要能报出精确数字, 而不是答非所问。</li>
        <li><strong>白名单严不严</strong>: 只有你点名加入的会话才会被回复, 名单外的一律不碰, 这是安全底线。</li>
        <li><strong>会不会乱发</strong>: 重复消息、群聊未点名、名单外联系人都要能自动挡下, 不能"见消息就回"。</li>
        <li><strong>额度用完怎么处理</strong>: 正规做法是<strong>用完即停、不偷偷降级</strong>——明确告诉你已停, 而不是背着你说些言不由衷的话。</li>
      </ul>

      <h2>三、机器人怎么弄: 四步上手</h2>
      <p>以桌面 AI 助手为例, 从下载到第一句自动回复:</p>
      <ol>
        <li><strong>下载安装</strong>: Windows 10/11 电脑装客户端, 注册即用永久免费层, 每天 30 条, 不绑卡。</li>
        <li><strong>白名单選会话</strong>: 把要自动接待的客户会话加进名单, 其余不碰。</li>
        <li><strong>上传学习资料</strong>: 价目表、常见问答、产品参数传上去, AI 拆成一条条知识, 回复时引用。</li>
        <li><strong>选人设、点开始</strong>: 挑一个回复风格, 点开始运行, 机器人就按你的资料值守了。</li>
      </ol>

      <h2>四、免费版能用吗？关于"免费下载"的实话</h2>
      <p>能。永久免费层每天 30 条回复额度, 核心功能都在, 适合先验证效果。真正的成本在于: 额度用完就停, 需要时再买加油包(永久有效、没用完不清零)或升级月卡。所以"免费下载"是真的免费, 不合适不花钱, 合适了再按用量付费。</p>

      <h2>五、4 个避坑点</h2>
      <ul>
        <li>别信"零封号"承诺 —— 没有任何工具能做到绝对零风险。</li>
        <li>别买要先交年费才能试用的 —— 先用免费层验证。</li>
        <li>别把内部材料、报价底价直接丢给不受控的服务 —— 选聊天记录留本机的方案。</li>
        <li>别追求"回得越多越好" —— 挡下无效消息、回好有效消息, 才是机器人该有的分寸。</li>
      </ul>
    </div>
  </div>
</section>

<section class="section" style="padding-top:0">
  <div class="container">
    <div class="cta-card reveal">
      <h2>先用免费层, 亲手试试机器人</h2>
      <p>每天 30 条, 注册即用, 不绑卡付费。</p>
      <div class="cta-actions">
        <a href="../../index.html#download" class="btn btn-primary btn-lg">免费下载（Windows）</a>
        <a href="../../articles/weixin-auto-reply-setup/" class="btn btn-ghost btn-lg">看分步设置教程</a>
      </div>
      <div class="cta-sub">Windows 10 / 11 · 约 38 MB · 无需绑卡付费</div>
    </div>
  </div>
</section>
"""

# ============ 文章 B: 企业微信自动回复设置位置 ============
art_b = dict(
    canonical="wecom-auto-reply-where-set",
    title="企业微信自动回复在哪里设置？欢迎语与机器人开启步骤（2026）| 微客AI助手",
    desc="企业微信自动回复在哪里设置？分两种：官方自带的欢迎语/快捷回复在管理后台设置；想让 AI 按你的知识库自动回复客户消息，则用 Windows 桌面助手，白名单选会话、上传资料、点开始即可。本文讲清两种入口的查找位置与开启步骤。",
    keywords="企业微信自动回复在哪里设置,企业微信自动回复怎么开启,企业微信自动回复设置步骤,企业微信自动回复欢迎语,企业微信自动回复机器人,企业微信自动回复软件",
    og_title="企业微信自动回复在哪里设置？欢迎语与机器人开启步骤",
    og_desc="官方欢迎语/快捷回复在管理后台；AI 按知识库自动回复客户消息用桌面助手。讲清两种入口的查找位置与开启步骤。",
    published="2026-12-02", modified="2026-12-02",
    breadcrumb_name="企业微信自动回复在哪里设置",
    faqs=[
        ("企业微信自动回复在哪里设置？", "看你说的'自动回复'是哪一种：官方欢迎语和快捷回复在企业微信管理后台设置；想让 AI 按你的资料自动回复客户消息，则在 Windows 电脑装桌面 AI 助手，白名单选会话、上传资料、点开始。"),
        ("企业微信的欢迎语在哪里开？", "在管理后台的'客户联系'相关配置里可以设置新客欢迎语，适合打招呼，但它是固定话术，不会按客户问的问题作答。"),
        ("官方欢迎语和 AI 自动回复有什么区别？", "欢迎语是固定内容、只在特定时点触发；AI 自动回复是客户每问一句，按你的知识库生成对应回答，能报价、能答疑，但要注意额度与白名单设置。"),
        ("企业微信能用桌面 AI 助手自动回复吗？", "可以。桌面助手识别会话窗口、按你的知识库生成回复、用标准输入方式发出，和白名单会话配套使用；这类功能通常在专业版及以上解锁，具体以你购买的套餐为准。"),
    ],
)
hero_b = """<header class="page-hero">
  <div class="container">
    <div class="crumb"><a href="../../index.html">首页</a> › <a href="../../articles/">全部文章</a> › <span>企业微信设置</span></div>
    <div class="eyebrow"><i>03</i> 企业微信设置</div>
    <h1>企业微信自动回复在哪里设置？<span class="grad">欢迎语与机器人开启步骤</span></h1>
    <p class="lede">企业微信自动回复在哪里设置？分两种情况：官方自带的欢迎语、快捷回复在管理后台配置；想让 AI 按你的知识库自动回复客户消息，则用 Windows 桌面助手 —— 白名单选会话、上传资料、点开始即可。本文把两种入口的查找位置与开启步骤一次讲清。</p>
    <div class="actions">
      <a href="../../index.html#download" class="btn btn-primary btn-lg">免费下载（Windows）</a>
      <a href="../../articles/wecom-auto-reply-guide/" class="btn btn-ghost btn-lg">看完整设置指南</a>
    </div>
    <p class="meta">微客AI团队 · 2026-12-02 · 阅读约 6 分钟 · Windows 10 / 11 · 约 38 MB · 注册即用永久免费层，不绑卡</p>
  </div>
</header>

<section class="section">
  <div class="container">
    <div class="prose">
      <p>搜"企业微信自动回复在哪里设置"的人, 往往其实是两类需求混在一起: 一类只是想给新客户发个<strong>固定欢迎语</strong>; 另一类是想让 AI <strong>按客户问的问题作答</strong>, 比如报出精确报价。这两件事的入口完全不同, 先分清再动手, 能省很多时间。</p>

      <h2>一、固定的欢迎语 / 快捷回复：在管理后台</h2>
      <p>如果你要的是"客户加进来自动发一句欢迎语"或"点击快捷回复", 这在企业微信管理后台的客户联系相关配置里设置。它的特点是:</p>
      <ul>
        <li><strong>固定内容</strong>: 设好什么话就发什么话, 不会按客户的问题变化。</li>
        <li><strong>特定时点触发</strong>: 多是新客添加、特定入口时触发, 不是客户每问一句都回。</li>
        <li><strong>适合打招呼</strong>: 引导客户留需求、发资料, 适合做第一步接待。</li>
      </ul>
      <p>这类需求用官方功能就够了, 不必装第三方软件。</p>

      <h2>二、按知识库自动回复客户消息：用桌面助手</h2>
      <p>如果你要的是"客户问 XX 多少钱, AI 就按我的价目表回出精确数字", 官方固定欢迎语做不到, 需要用 Windows 桌面 AI 助手。开启步骤如下:</p>
      <ol>
        <li><strong>安装并登录</strong>: Windows 10/11 电脑装客户端, 注册即用永久免费层。</li>
        <li><strong>把会话加入白名单</strong>: 只有点名的会话才会被自动回复, 名单外一律不碰 —— 这是安全底线。</li>
        <li><strong>上传知识资料</strong>: 价目表、常见问答、产品参数传上去, AI 拆成原子知识, 回复时引用, 报价数字和你给的资料一致。</li>
        <li><strong>选风格、点开始</strong>: 挑好回复风格, 点开始运行, 助手就按你的资料值守了。这类能力通常在专业版及以上解锁, 以你购买的套餐为准。</li>
      </ol>

      <h2>三、欢迎语和 AI 自动回复, 怎么配合</h2>
      <p>最实用的组合是: 官方欢迎语负责"第一句话"——打招呼、引导客户说需求; 桌面 AI 助手负责"后面的对话"——客户真问价、问参数时按知识库精准作答。这样既利用了官方能力的稳定, 又补上了固定话术不会答疑的短板。</p>

      <h2>四、设置与使用的三个注意点</h2>
      <ul>
        <li><strong>额度用完即停</strong>: 正规做法是明确停止自动回复、不偷偷降级成别的模式; 需要时买加油包或升级即可恢复, 额度按月一次性全额释放。</li>
        <li><strong>默认严格白名单</strong>: 名单外会话、群聊未点名、重复消息都自动挡下, 避免乱发。</li>
        <li><strong>聊天记录留本机</strong>: 只有需要回复的那条消息, 在生成回复的瞬间加密送云端处理, 服务器不留存。</li>
      </ul>
    </div>
  </div>
</section>

<section class="section" style="padding-top:0">
  <div class="container">
    <div class="cta-card reveal">
      <h2>先分清你要哪种, 再动手</h2>
      <p>固定欢迎语用官方功能; 按知识库答疑用桌面助手, 免费层先用着。</p>
      <div class="cta-actions">
        <a href="../../index.html#download" class="btn btn-primary btn-lg">免费下载（Windows）</a>
        <a href="../../articles/wecom-auto-reply-guide/" class="btn btn-ghost btn-lg">看完整设置指南</a>
      </div>
      <div class="cta-sub">Windows 10 / 11 · 约 38 MB · 无需绑卡付费</div>
    </div>
  </div>
</section>
"""

for art, hero in [(art_a, hero_a), (art_b, hero_b)]:
    h = head(
        art["title"], art["desc"], art["keywords"], art["canonical"],
        art["og_title"], art["og_desc"], art["published"], art["modified"],
        art["faqs"], art["breadcrumb_name"]
    )
    html = build(h, hero, "")
    outdir = os.path.join(out_root, art["canonical"])
    os.makedirs(outdir, exist_ok=True)
    with open(os.path.join(outdir, "index.html"), "w", encoding="utf-8", newline="\n") as f:
        f.write(html)
    print("生成:", outdir, "行数:", html.count("\n")+1)
