# 微客AI SEO 执行日志

> 方案见 `docs/SEO-启动方案-20260912.md`。本文件只记执行结果与证据，按时间倒序追加。

---

## 2026-09-14 凌晨补遗: 站内回链补全 + 配额账本落账 + 站外数据首采 ✅

### features/faq 回链补全（验证器缺口①）
- features/index.html 与 faq/index.html 各插入"延伸阅读"段（指向⑤⑥⑦，锚文本互异）
- validate-pages.cjs 注册页 8→**10 页 ALL PASS**（features/faq 首次纳入校验）
- 部署实测: features **200** / faq **200**; 百度 `{"remain":2,"success":2}` + IndexNow **200**（今日百度配额 10→剩 2）

### 配额账本落账（验证器缺口②）
- `scripts/logs/weikeai_quota_ledger.jsonl` 按原 schema 补记 3 行（profile=builtin-browser）:
  - 165245314 复盘体——**老板 9/14 红线拍板已删除，存档行勿计配额**（实测 404 证实删除）
  - 165245622 5000 字功能向（今日有效第 1 篇）
  - 165252506 新手实操教程体（今日有效第 2 篇）

### 站外数据首采（验证器缺口③, curl 反爬改内置浏览器实测）
- CSDN 165245622「10 个真实功能逐个讲」: **84 阅读**
- CSDN 165252506「给小店装上 AI 客服的第一天」: **1 阅读**（发布 1 小时内）
- CSDN 165245314: **404**（老板删除实锤，非反爬假阴性——浏览器实测）
- 头条 7684354115790570047（creator 后台实测）: 已发布，**展现 7→12**（9/14 白天→凌晨），阅读 0
- 更正: 前夜日志"今日已发三篇"口径有误——9/14 有效发布=165245622+165252506 两篇，165245314 为被删存档

---

## 2026-09-14 夜间自主任务: 批次B ⑤⑥⑦上线 + CSDN 第3篇发布 ✅

### 官网长尾文章 ⑤⑥⑦（本地写作 → 校验 → 部署 → 推送，全程实证）
- **⑤ 话术模板**: `/microai/articles/weixin-kefu-reply-templates/`「微信客服自动回复话术模板: 30 句直接可用(2026 版)」— 六场景30句+人机分工表, 打"话术"意图
- **⑥ 封号安全**: `/microai/articles/weixin-auto-reply-ban-risk/`「微信用 AI 自动回复会不会封号? 风险来源与安全做法」— 封号四来源拆解+协议外挂vs桌面端对比表+四条红线, 打"封号/安全"意图
- **⑦ 上手教程**: `/microai/articles/weikeai-getting-started/`「微客AI助手上手教程: 从下载到第一条自动回复」— **HowTo JSON-LD** 五步骤, 打品牌+教程意图
- 站内动作: sitemap 11→**14** 条(首页 lastmod→09-14) + 首页 footer 增 3 入口 + 5 篇老文章各插"相关阅读"互链(锚文本各异)
- validate-pages.cjs **8 页 ALL PASS** (标签配平+JSON-LD+canonical+内链)
- 部署实证: 3 新页 + sitemap 全部 HTTP **200**
- 推送回执: 百度 API `{"remain":4,"success":4}` (今日配额 10→剩 4) + IndexNow **200**
- 红线自查: 全文零内部技术细节(无阈值/算法/闸门字样), 广告法绝对化用语扫描通过

### CSDN 第 3 篇发布 ✅（内置浏览器全流程, 第 5 次成功复用该管线）
- 标题: 「给小店装上 AI 客服的第一天:从下载到第一条自动回复全记录」
- ID/公开页: **165252506** → `https://blog.csdn.net/jingli9/article/details/165252506`
- 正文 2046 字(实操教程体, 与①复盘体②功能体错角度), 标签"人工智能", 原创
- 外链复核: `#content_views a[href*="dingdang.asia"]` count=**2** ✅ (均为 [锚文本](url) 格式)
- 配额账本: CSDN 9/14 用量 +1（当日有效=165245622+165252506；165245314 为老板删除的存档行, 见凌晨补遗更正）

### 收录复查（同日二次, curl）
- 搜狗 site: 0 条(沙盒期维持) / 必应 curl 302 不可判(以站长面板为准) / 百度直查跳过(验证码)
- 判定: 沙盒期正常, 无异常信号

---

## 2026-09-14 首次收录复查 + 头条过审确认 ✅（知乎待扫码）

### 收录复查（提交后第 2 天，curl 实测）
- **百度**: `site:dingdang.asia` 相关结果约 1 条 = **叮当小宝根站**（域根已进百度索引）；/microai/ 页面尚未放出，符合沙盒期预期
- **搜狗**: site:=0（9/12 抓过首页，site 语法有延迟）
- **必应**: site: 显示"约 50 个结果"是**垃圾宽松匹配**（实际 cite 全是知乎/百度经验，0 条 dingdang.asia）——bing 的 site: 计数不可信，以后以 Webmaster 面板为准
- 判定: 一切正常，新站沙盒期 1~3 个月，IndexNow+API 推送通道都在工作

### ✅ 头条过审实锤（9/12 发布的那篇）
- 作品管理列表: 「微信消息回不过来怎么办？这款桌面AI助手让自动回复不再像机器人」状态**已发布**（09-12 03:03 首发）
- 公开页: `https://www.toutiao.com/item/7684354115790570047/` HTTP 200，标题完整
- 数据: 展现 7 / 阅读 0 / 点赞 0 / 评论 0（刚过审，无流量正常）
- ⚠文内无 dingdang.asia 外链（头条审核环境不放外链，产品名「微客AI助手」在文中提及）——头条渠道价值=品牌曝光，外链靠 CSDN/知乎

### ⛔ 知乎复查: 老板拍板暂停（9/14）
- 登录环境问题双重受阻: ①内置浏览器走本机系统代理, 代理出口 IP 被知乎风控, **短信验证码拒发**（老板实测收不到）; ②改扫码登录后报**「参数请求异常」**（同样疑似代理出口风控）
- **老板拍板: 知乎先不做了**。9/12 的 3 篇专栏（p/2081936629904717277、p/2081936978577309933、p/2081937324544471180）状态维持"在审/不可见"判定, 不重发不删除
- 若日后重启知乎: 代理加直连规则(zhihu.com)或用手机热点网络再扫码, 登录后再查 creator 内容管理
- 头条登录态已由老板扫码重建在内置浏览器（后续复查直接可用）

---

## 2026-09-14 批次B 后两篇上线，批次B 完成 ✅

- ③`/microai/articles/weixin-ai-kefu-price/` — 「微信 AI 客服机器人多少钱一个月? 2026 价格与效果详解」（打"多少钱"：档位表/额度规则/选档方法/值不值一笔账）
- ④`/microai/articles/siyu-auto-reply-guide/` — 「私域消息秒回: 小商家 AI 自动回复实操指南(2026 版)」（打"私域/小商家"：适不适合判断/选工具三硬标准/三步设置/知识库优先级/拟人技巧/三条安全线/第一周五项验收表）
- sitemap 9→11 条（lastmod 2026-09-14）；首页 footer 产品栏 +2 内链；四篇文章互链闭环
- validate-pages.cjs ALL PASS（5 页 JSON-LD/canonical/内链/标签配平）
- 部署 ECS 全 HTTP 200；百度 API `{"remain":8,"success":2}`（9/14 配额）；IndexNow HTTP 200
- **批次 B 站内长尾矩阵至此 4/4 完成闭环**（怎么设置/哪个好/多少钱/私域实操）

---

## 2026-09-14 CSDN 重发 5000 字功能向文章 ✅（165245314 被老板删除后重发）

- 老板看了第 2 篇后反馈「太技术了，别人能吸取经验，不想透明分享独家技术」→ **删文重发**，并定下内容红线：只写功能与体验，禁写算法/判据/阈值/闸门参数（已入 memory: feedback-offsite-articles-features-not-tech）
- 新文章：**《一个人做私域，AI 客服能帮你到什么程度？10 个真实功能逐个讲》**（标题 32 字 / 正文 5005 字）
  - 公开 URL：**`https://blog.csdn.net/jingli9/article/details/165245622`**
  - 结构：10 个功能（分清谁说话/事实卡拦错价/学习发送库分离/严格白名单/拟人表达/办事记账/语音转文字/额度不冷场/人工兜底弹窗/十分钟上手）+ AI 客服的一天时间线 + 4 步开始 + 3 个买前顾虑 + 官网链接
  - 每个功能都带「怎么验证」——给读者验收方法，不给实现原理；技术泄密自查（阈值/像素/占比/判据等词）零命中
- **⚠重要教训（站外发布通用）**：CSDN 的 Markdown **不会把裸 URL 自动转成链接**——首发布后实测正文 `<a href*="dingdang.asia">` 数量=0，纯文本网址没有外链价值；必须写成 `[锚文本](url)`。已改并重发，公开页实测 **2 个 dingdang.asia 外链** ✓
- 发布管线全程内置浏览器（编辑已有文章=editor.csdn.net/md/?articleId=xxx，重打正文→发布设置保留→确认），复核走 `#content_views a[href*="dingdang"]` locator 计数

---

## 2026-09-13 CSDN 第 2 篇发布成功 ✅（首次用内置浏览器，BitBrowser 弃用）

- **老板拍板：以后站外发布一律用内置浏览器（ZCode browser-use），BitBrowser 弃用不再找**
- 文章：「给微信个人号做 7×24 AI 客服：上线后暴露的 5 个工程问题与解法」（36 字标题 / 2014 字正文，复盘体覆盖 5.8.7~5.8.12 真实功能）
- **公开 URL：`https://blog.csdn.net/jingli9/article/details/165245314`**
- 发布复核（内置浏览器实读公开页）：H1 标题 ✓ / 正文含官网外链 dingdang.asia/microai/ ✓ / 账号 jingli9 ✓ / 原创 + 标签(人工智能/微信/算法) + 摘要已填 + 全部可见
- 登录方式：CSDN 微信扫码（老板人肉扫一次，登录态留在内置浏览器）
- ⚠内置浏览器发布管线要点（复用）：editor.csdn.net/md/ 的标题框是**隐藏 React 代理输入**（locator click 会超时），用 `cua.click 坐标 → Ctrl+A → cua.type` 键入；正文同理（点击编辑区→Ctrl+A→Delete→分 400 字块 cua.type）；`playwright.evaluate` 返回值恒为空对象（只能执行不能读回），验证一律走 domSnapshot/截图；标题字数在顶栏 N/100 计数器可读
- 头条 1 篇 + 知乎 3 篇审核状态复查：旧登录态随 BitBrowser 丢失，**如需复查需老板各扫一次码**（creator.douyin.com / zhihu.com），待老板发话

---

## 2026-09-13 CSDN 第 2 篇成稿（批次C 补充，发布待 BitBrowser）

- 老板令「根据我们最新的版本和功能，写一篇CSDN」→ 成稿 `D:\workbuddy\2026-07-28-20-35-17\seo-backlinks\2026-08-23\微客AI助手\07-csdn-上线后暴露的5个工程问题.md`
- 标题 36 字：「给微信个人号做 7×24 AI 客服：上线后暴露的 5 个工程问题与解法」；正文约 2000 字，复盘体（demo 全绿/真实世界全崩 主线）
- 覆盖最新版本真实功能：①气泡归属判据主题无关重构 v5.8.12（绝对量→位置+相对量占比，真机像素数字）②防复读三道闸（归属闸/单飞闸600s/回声闸）③任务栏模板匹配去背景（0.176→0.9999，v5.8.9）④事实卡数字校验错价打回 ⑤拟人记账话题死缠根治（v5.8.7）
- 合规自查：无广告法绝对化用语命中（"最初/绝对量"为技术词误报）；无防检测/风控规避表述；官网外链 + 版本号 + 试用入口在结尾；无客户可识别信息
- **发布受阻**：BitBrowser 客户端整机消失（见上节），恢复后用 `publish_csdn_md_v3` 链路发布（标题 click+keyboard.type，正文粘贴后验证长度）；也可老板手动贴 editor.csdn.net/md/ 发布

---

## 2026-09-13 批次B 站内长尾文章前两篇上线 + 新 URL 推送 ✅

> 老板令「开始SEO推广」。按方案批次B默认顺序写①②，全部走既定部署通道。

### ✅ 新增 2 篇长尾文章（本地写好 → scp ECS → curl 验收）
1. `/microai/articles/weixin-auto-reply-setup/` — 「微信自动回复怎么设置? 个人号 2026 最新方法」（打"怎么设置"）
   - 结构：无官方开关结论 → 三样准备 → 五步设置（下载/白名单/资料学习/人设/开始）→ 4 个"不像机器人"技巧 → 4 个新手疑问
2. `/microai/articles/auto-reply-software-comparison/` — 「微信自动回复软件哪个好? 5 类工具对比与避坑清单」（打"哪个好/推荐"）
   - 结构：按原理分 5 类（关键词App/协议群控/企微SCRM/云端代聊/桌面端AI）→ 一张表 → 5 条硬指标选购清单
   - 诚实性：**按"类"对比不点名竞品**（避免编造竞品参数——DingDangCS vs-competitors 教训）
- 每篇：Article + BreadcrumbList JSON-LD、canonical、og 标签、相关文章 3 内链（含互链+方案对比+features/faq）
- 价格事实与 FAQ 页一致（68/238/488，试用 7 天 500 条，加油包 19.8 元 700 条）；广告法自查：无"最/第一/100%"文案命中（命中的都在 CSS 里）

### ✅ 站内配套
- `sitemap.xml` 7 → 9 条（两篇新文章 lastmod 2026-09-13）
- 首页 footer 产品栏加 2 条内链（设置教程 / 选购指南）
- 校验：`website/validate-pages.cjs` 标签配平 + JSON-LD 解析 + canonical 唯一 + 内链规范 → **ALL PASS**（此前用 bash 正则数标签被 MSYS 路径转换坑出假阳性，弃用）

### ✅ 部署与推送（全部实测验收）
- scp：两篇文章目录 + sitemap.xml + index.html → ECS；curl 三 URL 全 **HTTP 200**，sitemap 9 loc
- 百度 API 推送 2 条新 URL：**`{"remain":8,"success":2}`**
- IndexNow（api.indexnow.org，长期密钥）推 2 新 URL + 首页：**HTTP 200**
- 头条/知乎审核状态复查：**受阻** — BitBrowser 客户端未运行（本地 API 127.0.0.1:54345 连接拒绝），全盘未搜到 BitBrowser.exe（C/D/E 递归 + 注册表卸载项 + 计划任务均无；只有 `AppData\Local\bitbrowser-updater\installer.exe`）→ **待老板**：告知 BitBrowser 装在哪/是否重装。复查脚本已备好：`scripts/check_weikeai_status_20260913.py`（只读 2 次 open 配额，查知乎3篇列表+头条作品管理）

### 备注
- 知乎 3 篇匿名 curl 全 403（反爬墙），匿名可见性无法用 curl 判定，必须走登录态浏览器（即上面的复查脚本）
- 百度 sitemap 配额（备案号同步）维持 9/12 结论：等 MIIT→百度库同步，周检查时重试

---

## 2026-09-12 BitBrowser 多平台文章发布（批次C 站外分发第一批）

> 链路：`D:\workbuddy\2026-07-28-20-35-17\seo-automation-plan\scripts\`（交接文档 HANDOVER-BitBrowser发布脚本-2026-09-12.md）
> 我的执行脚本 `publish_weikeai_20260912.py`（带配额记账）+ 一组 check_/toutiao_* 辅助脚本；配额账本 `scripts/logs/weikeai_quota_ledger.jsonl`，结果 `logs/weikeai_20260912_results.json`
> 文章 5 篇在 `D:\workbuddy\2026-07-28-20-35-17\seo-backlinks\2026-08-23\微客AI助手\`（02/03/04=知乎，05=CSDN，06=头条）+ 封面 weikeai-cover.png (1200×630)

### ✅ CSDN：真·公开发布成功（今天唯一实锤公开可见）
- 文章「微信私域自动回复的三种技术实现对比：协议注入、Hook、桌面视觉模拟」
- 成功 URL：`https://mp.csdn.net/mp_blog/creation/success/165016340`（与历史两次真成功同模式）
- 公开页复核：`blog.csdn.net/jingli9/article/details/165016340` HTTP 200，标题对，**dingdang.asia 外链在**，微客AI助手名称在
- 用 `publish_csdn_md_v3`（标题34字/正文827字长度校验过），标签自动选了教育电商/阿里云/程序员创富（脚本硬编码，不贴切但无碍）

### ⚠️ 头条：发布受理成功，审核中（历史20轮死关首次突破）
- 文章「微信消息回不过来怎么办？这款桌面AI助手让自动回复不再像机器人」（标题31字≥25门槛）
- 作品管理列表实锤：「09-12 03:03 审核中 · 首发 · 修改 · 删除作品」
- **突破原因**（当年20轮全败的三根因这次全修）：①标题≥25字（当年24字导致按钮disabled，被误判为遮挡问题）②真实鼠标坐标点击（JS click 点不动字节系组件；本地上传按钮 (705,289) 与 round17c 成功坐标一致）③封面图经 file chooser 上传成功（bodyImgs=2）
- 待复查：审核通过后公开页可见性（头条审核一般几分钟~几小时）

### ⚠️ 知乎：3 篇已入账但疑似卡审核（未公开可见，不重发）
- 3 篇专栏全部走完发布流程，拿到文章 ID：p/2081936629904717277、p/2081936978577309933、p/2081937324544471180
- 铁证状态：/p/{id}/edit 编辑页全部存活且内容在、无删除通知；但 内容管理列表（共10条，全是08-27~09-07旧文）里没有它们、匿名公开页「荒原」
- 判定：**审核中**（账号 8/24 有禁言记录「系统检测到多次违规」，新内容走先审后发属正常）。**不要重发**（会重复），1~2 天后复查 `creator/manage/creation/all` 状态列
- 对照组：8 月老文 p/2080289311463829997 匿名可见 → 荒原不是登录墙，是内容不可见

### 配额记账（9/12）
- open 3 次：zhihu(1) + csdn-toutiao 共用profile(2)。close 全部收窗。剩余 ~17 次
- 踩坑记录：Python stdout 重定向后台跑会攒缓冲，看进度要靠 ledger 文件和 BitBrowser 进程；头条 file chooser 必须真实鼠标点击才触发（JS click 无效，复现 round17c 结论）

---

## 2026-09-12 搜狗资源平台（手机号账号 159***）✅ 全部完成

### ⚠ 生产修复（老板批准）：nginx 80 端口缺陷补 301
- **发现**：`/etc/nginx/conf.d/dingdang.asia.conf` 的 80 端口块只有 acme-challenge include，无 root 无跳转 → http 流量半残（http://dingdang.asia/microai/ 404，首页命中默认块内容还是错的），搜狗验证因此失败（它查 http URL）
- **改动**：80 块内加一行 `return 301 https://$host$request_uri;`（acme include 在 return 前不受影响；LE HTTP-01 官方允许跟随 301，且 443 块同样有 acme include）
- 备份 `dingdang.asia.conf.bak-20260912_http301`；`nginx -t` 过 → reload
- **验证**：http 首页/microai/全 301 → https 200；https 200 不变
- 此修复对百度/必应爬虫同样是根治（此前 http 404 是全引擎隐患）
### ✅ 添加站点 + 验证
- 添加网站表单坑：域名填 `.site-adr input` 那个框（页面另有一个 el-input 是干扰项）；格式=纯域名不带 http(s):// 前缀（报错文案「不以http(s)://开头」）
- 站点 sid=75666337；验证文件 `sogousiteverification.txt` 内容=校验码 `wUy1kLspSH`（6小时有效，下载接口需页面内 fetch 带 cookie，curl 带 cookie 仍 302）
- 文件 scp 到 ECS 根 → 修完 nginx → 「完成验证」→ 状态**已验证根目录** ✅
### ✅ 资源收录 URL 提交
- 搜狗**不支持 sitemap 文件**（页面明示），走 URL 提交：4 条官网 URL 填入（Playwright fill 成功）→ 图形验证码老板人肉识别 + 点提交 → 表单清空无报错 = 受理 ✅

## 2026-09-12 必应 Webmaster Tools + IndexNow（全部完成 ✅）

### ✅ 站点验证
- 老板 Microsoft 账号登录（账号下已有 aijpjobs.com / tool.aijpjobs.com）
- Add site `https://dingdang.asia/` → XML 文件验证：`BingSiteAuth.xml`（user=23B6BFE975CF5CF1CB06AF4C3D9B15AB）由 AI scp 到 ECS `/var/www/dingdang.asia/`，curl 200 内容一致 → 平台点 Verify **通过**（站点已进站点列表）
### ✅ Sitemap 提交
- `https://dingdang.asia/sitemap.xml` → 状态 **Submitted - Processing**（Submit 后弹窗关闭，表格出现该条）
### ⏭ URL Submission 页
- 新站无配额，页面只有 "No pages found" 无表单 → 跳过（sitemap 已覆盖）
### ✅ IndexNow 即时推送（覆盖 Bing/Yandex/Naver/Seznam）
- 密钥 `b6db67ebf5e5e227b3238c3383e386d9`，密钥文件 `https://dingdang.asia/b6db67ebf5e5e227b3238c3383e386d9.txt`（curl 200）
- POST api.indexnow.org 4 条 URL（同百度那 4 条）→ **HTTP 200 接受**
- 复用：以后新文章发布后，同样 POST 一次即可（密钥和文件长期有效）
### 自动化备忘
- 必应的合成点击大多也被拒（Playwright click 超时），但 evaluate JS click 有效（Verify/Submit 都是这么点的）；「Submit sitemap」那次 Playwright click 意外成功——说明本机 IAB 输入桥是间歇性坏，每次先试 Playwright、失败立刻换 evaluate

---

## 2026-09-12 百度搜索资源平台（账号 sunnyAlex88）

### ✅ 核心：官网 4 条 URL 已推送百度（API 提交）
- dingdang.asia **已在本账号验证过**（站点管理可见，验证文件 `baidu_verify_codeva-PW6VODHQQ6.html` 在 ECS 根目录，curl 200）——免验证直接提交
- API 接口：`http://data.zz.baidu.com/urls?site=https://dingdang.asia&token=YnBq9ycxp6jwWBpU`（token 在普通收录页可见）
- 推送 4 条（`/tmp/weikeai_urls.txt`）：
  - https://dingdang.asia/microai/
  - https://dingdang.asia/microai/features/
  - https://dingdang.asia/microai/faq/
  - https://dingdang.asia/microai/articles/weixin-kefu-auto-reply/
- **返回：`{"remain":6,"success":4}`**（API+手动共享配额每日 10 条，sitemap 配额独立）
- 数据面板佐证零收录基线：展现量 0 / 点击量 0 / 索引量无数据

### ⛔ sitemap 提交：被配额卡住，配额提升被百度备案校验卡住（进行中，非本方可解）
- sitemap 页显示「今日提交上限：0条」，页面提示：**填写主体备案号可提高每日提交上限**
- 站点属性 → 主体备案号：未填写。填入 `沪ICP备2026030933号`（官网页脚为 沪ICP备2026030933号**-2**，-2 是域名编号，主体号不带后缀）后确定，百度返回：
  > 「暂未查到您网站的备案信息。如您的网站已备案，可通过"反馈中心"-"填写备案号"提交反馈，提供相应证明材料后完成备案设置。」
- 判断：**备案号是 2026 年新下发的，工信部→百度的备案库同步未完成**（新备案同步延迟数周~数月属常态），非号码错误（号码以老板备案证书为准，页脚 10 位数字格式也偏新，已提醒老板核对证书）
- 后续三条路（等老板拍板，不急）：
  1. 等 MIIT→百度同步（零操作，定期回来重试填备案号）
  2. 「反馈中心」提交备案号反馈+证明材料（老板人工，需上传备案证书，审核数天）
  3. 站点属性「关联主体」（账号级实名主体，同样老板人工）

### 自动化坑（复用价值）
- 本会话 IAB 的 CUA 输入桥失效（对照实验：点击输入框 activeElement 不变）→ 所有真实点击只能老板代点；Playwright `fill`/`evaluate` 正常
- 百度平台弹窗只认 `isTrusted` 事件：JS click / 完整鼠标事件序列派发 / jQuery trigger 全部无效
- 平台页面导航普遍 >10s 超时，goto 超时后等 2~3s 再读快照即可（页面其实已加载）
- 微客AI官网4页在百度数据面板「索引量」暂无数据（预期，推送后 1~2 周观察）

### 下次复查（每周）
- `site:dingdang.asia` 百度/必应/搜狗收录数；索引量页面看 /microai/ 是否进索引
- 新文章发布后：先 API 推送（当日配额内），再补 sitemap（若配额已解锁）

---

## 2026-09-15 批次C: 网站内容充实（老板令「充实网站内容优化SEO」）

### ✅ 4 篇新长尾文章上线（不与批次B选题撞车，全站 12 篇）
- `articles/weixin-voice-to-text/` — 微信语音怎么转文字（语音转写理解特色；FAQPage JSON-LD）
- `articles/weixin-faq-auto-answer/` — 常见问题自动回复搭建（知识库专题；FAQPage JSON-LD）
- `articles/weixin-message-overload/` — 消息太多回复不过来怎么办（四象限分流，流量入口页）
- `articles/weishang-auto-reply/` — 微商自动回复（人群词；FAQPage JSON-LD）
- 内容全部对齐真实产品事实：白名单/事实卡拦截/月卡68元2800条/试用7天500条/加油包19.8元700条不清零/到期停服续费恢复 —— 零编造
### ✅ 全站互链
- 首页 footer 文章列表 8→12；features 延伸阅读 +2；5 篇老文章「相关阅读」行各 +1 条指向新文章；新文章 related 卡片+相关阅读互链闭环
- 补丁脚本 `scripts/seo-batchC-20260915.cjs`（锚点唯一断言，可重入）
### ✅ 站点文件
- `sitemap.xml` 14→18 条 URL，index/features lastmod→2026-09-15
- 新增 `/microai/llms.txt`（AI 爬虫结构化摘要：产品/价格口径/12 篇文章/事实边界）
- `validate-pages.cjs` 清单 +4，14 页 ALL PASS（标签配平/JSON-LD 解析/canonical 唯一/内链规范）
### 部署与提交
- ECS 13 个变更文件 scp + sha256 对账 **13/13 SHA-OK**；线上 4 篇 200 + llms.txt 200 + sitemap 18 条
- IndexNow: **HTTP 200**（12 条 URL，覆盖 Bing/Yandex/Naver/Seznam）
- ⚠ 百度 API 返回 `{"error":400,"message":"over quota"}`（当日配额已尽）→ **待办: 次日配额重置后重推** index+4 新文章共 5 条

---

## 2026-09-15 夜班 批次D（目标模式自主批, 03:07-04:40）

### ⚠ 并行会话协同（重要作业记录）
- 发现另一会话在同仓库同站点工作（品牌改名 叮当小宝goPlus→叮当小宝CS、新写 `articles/weixin-group-auto-reply/` 并部署、扩根 sitemap）。处置: 我方 D1 选题让出、采纳对方品牌修正与其文章、全部改动锚点式叠加、每次部署前重放可重入补丁。
- **教训: 两个会话不要同时跑网站批**（本次靠 sha 对账+发布前重放校验避免互覆）。

### ✅ 上线内容
- 3 篇新文章: `weixin-after-hours-reply`(下班后回复) / `free-wechat-auto-reply`(免费方案盘点) / `wecom-auto-reply-guide`(企微设置汇总+个人号补位)。选题依据 4 组 SERP 实查（个人号角度=缺口, 见 `docs/SEO-关键词库.md`）。
- FAQ +6 问（加油包不清零/到期停复/语音/群/企微/下班后），FAQPage JSON-LD 12→24 问。
- 首页 footer 文章列表 12→16 条（含并行会话的群文章）。
- `scripts/seo-batchD-20260915.cjs` / `faq-expand-20260915.cjs` 锚点断言可重入。
- validate-pages.cjs 18 页 ALL PASS；ECS 逐文件 sha 对账全 OK（踩坑: ssh mkdir 后 scp 目录路径没落 index.html 且 case 守卫静默跳过 → DEPLOY-ALL-OK 假阳性; 另 ssh mkdir 产生的目录权限 403, chmod 755/644 修复）。

### ✅ 根 sitemap 终态
- 47 条 = 叮当 25 + microai 22（含并行会话 group 文章与我方 3 篇），ECS 备份 .bak2/.bak3, sha 对账 OK, IndexNow 200。
- 权责记录: 根 sitemap 管理位 = `D:\promo` 镜像 + ECS `/var/www/dingdang.asia/sitemap.xml`；**microai sitemap 每次变更后必须重跑 `scripts/merge-root-sitemap-20260915.cjs` 同步根 sitemap**（脚本需按当时条数改断言）。

### ⏸ 百度
- 03:07 / 04:12 两次推送均 over quota（9/15 当日额度被同账号宣传批用完）→ **待 9/16 重置后推 5 条**: 首页 + 批次C 4 篇。

### 提交
- `6bec665`(批次D 网站) / `74193ed`(P4 embed 闸, 未部署) / `7533b92`(P5 overlay, 未发版) / `be63783`(P6 进度单测, 未发版)

### ✅ 批次D 第4篇（验证器复核后补足, 05:10 前后）
- `articles/taobao-seller-wechat-reply/`（淘宝卖家微信接待: 客户加微信之后的接待/合规红线）——选题取自关键词库候补池, SERP 实查确认缺口（全网都在讲"怎么引流", 没人讲"加上之后怎么接"）; FAQPage JSON-LD。
- 链路: 补丁 `scripts/seo-batchD4-20260915.cjs` → validate-pages **19 页 ALL PASS** → ECS 3 文件 sha 对账 OK（mkdir 后 chmod 755/644 防 403）→ 线上 200 → 根 sitemap 重同步 **48 条 / microai 23**（备份 .bak4, sha OK）→ IndexNow 200。
- 微客AI sitemap 现为 **23 条**。

### 📋 下一次百度配额窗口重推清单（9/17, 配额 10 条内）
9/16 窗口已被两个自动化占满（00:30 automation-2ca537b2 推 7 条 + 00:40 automation-78b525c8 推 3 条批次D 文章, 合计 10）。
以下 2 条记入 **9/17** 重推清单（首页 + 第4篇）:
- https://dingdang.asia/microai/
- https://dingdang.asia/microai/articles/taobao-seller-wechat-reply/
（回执核对: 9/16 之后先查上述两个自动化的 success 回执, 再推本清单。）

- 2026-09-16 01:15 批次D 3条补推回执 (本会话手动执行, 原 automation-78b525c8 启动失败 lifecycleStatus=failed runCount=0): POST data.zz.baidu.com/urls → {"remain":0,"success":3} — 当日配额 10 条用满 (00:30 自动化 7 条 + 本次 3 条)。三条: weixin-after-hours-reply / free-wechat-auto-reply / wecom-auto-reply-guide。
