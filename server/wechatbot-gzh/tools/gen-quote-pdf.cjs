// 生成测试用报价单 PDF (老板令 10/1 ②: 「你弄一个测试文档。我没有报价单」)
// 内容 = 4 款产品真实价格 (与租户7 GzhKb 26条逐字一致), 同时用于微客AI控制台解析链演示。
const PDFDocument = require("pdfkit");
const fs = require("fs");

const doc = new PDFDocument({ size: "A4", margin: 56 });
doc.pipe(fs.createWriteStream("D:/tmp/报价单-由杉信息.pdf"));

doc.registerFont("msyh", "C:/Windows/Fonts/simhei.ttf");
doc.registerFont("msyhbd", "C:/Windows/Fonts/simhei.ttf");

doc.font("msyhbd").fontSize(20).text("上海由杉信息技术中心", { align: "center" });
doc.moveDown(0.2);
doc.font("msyh").fontSize(14).text("产品报价单", { align: "center" });
doc.moveDown(0.5);
doc.fontSize(10).fillColor("#666666")
  .text("官网：dingdang.asia    日期：2026-10-01", { align: "center" });
doc.fillColor("#000000").moveDown(1);

const rows = [
  ["产品", "版本", "价格", "说明"],
  ["微客AI助手", "体验版", "注册即可享受免费试用", "注册即可享受免费试用"],
  ["", "标准版", "68 元/月", "季付168/年付408, 月2800条"],
  ["", "专业版", "238 元/月", "季付588/年付1428, 月12000条"],
  ["", "畅享版", "488 元/月", "季付1180/年付2980, 不限量"],
  ["", "加油包", "19.8 元", "加 700 条, 不清零"],
  ["叮当小宝CS", "体验版", "注册即可享受免费试用", "注册即可享受免费试用"],
  ["(电商AI客服)", "标准版", "68 元/月", "年卡398, 月2800条"],
  ["", "专业版", "198 元/月", "年卡1188, 月12000条"],
  ["", "畅享版", "498 元/月", "年卡2988, 不限量日封顶2500条"],
  ["智检卫士", "月卡", "48 元", "不限检测次数"],
  ["(淘宝合规预检)", "季卡", "128 元", "约43元/月"],
  ["", "年卡", "398 元", "约33元/月"],
  ["企微/公众号云客服", "标准版", "68 元/月", "价格与微客AI助手一致"],
  ["(网页端开通)", "专业版", "238 元/月", "同上"],
  ["", "畅享版", "488 元/月", "同上, 年卡约半年价"],
];

const x = [56, 156, 266, 386];
const y0 = doc.y;
const lh = 22;
rows.forEach((r, i) => {
  const y = y0 + i * lh;
  if (i === 0) {
    doc.font("msyhbd").fontSize(11);
    doc.rect(x[0] - 4, y - 4, 456, lh).fill("#eef2f7");
    doc.fillColor("#000000");
  } else {
    doc.font("msyh").fontSize(10.5);
  }
  r.forEach((cell, j) => {
    doc.fillColor("#000000").text(cell, x[j], y, { lineBreak: false });
  });
});
doc.y = y0 + rows.length * lh + 24;
doc.x = 56;

doc.font("msyh").fontSize(10).fillColor("#444444");
doc.text("说明：", { continued: false });
doc.list([
  "以上均为软件授权费用，年卡约按半年价计。",
  "AI 回复 1 条扣 1 条额度；知识库直接命中的秒答不扣额度。",
  "商品学习 1 个扣 5 条；知识库文档解析 1 个文件扣 5 条。",
  "付款后立即生效，发票与对公转账请联系客服。",
]);
doc.moveDown(1.5);
doc.fontSize(9).fillColor("#999999")
  .text("上海由杉信息技术中心 · 由此单仅作报价参考，最终以官网为准", { align: "center" });

doc.end();
console.log("PDF written");
