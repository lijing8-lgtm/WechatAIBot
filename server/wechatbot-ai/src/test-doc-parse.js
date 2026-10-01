// test-doc-parse.js — doc_parse 自测 (2026-10-01 文档解析对齐批)
//   夹具全部现场合成 (zip 手写 store 模式, 零外部依赖、零网络): 覆盖 xlsx 共享串/内联串、
//   docx 段落、pptx 幻灯片、pdf FlateDecode、编码闸、炸弹闸、扩展闸。
//   跑法: node src/test-doc-parse.js
const assert = require("assert");
const zlib = require("zlib");
const path = require("path");
const { extractDocText, readZip } = require(path.join(__dirname, "doc_parse.js"));

/* ---- 手写 zip (store 模式, 合法 central directory) ---- */
function crc32(buf) {
  let c, crc = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = (crc ^ buf[i]) & 0xff;
    for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
    crc = (crc >>> 8) ^ c;
  }
  return (crc ^ 0xffffffff) >>> 0;
}
function makeZip(entries, deflate) {
  const parts = [], central = [];
  let off = 0;
  const enc = (s) => Buffer.from(s, "utf8");
  for (const [name, content] of entries) {
    const data = Buffer.isBuffer(content) ? content : enc(content);
    const stored = deflate ? zlib.deflateRawSync(data) : data;
    const method = deflate ? 8 : 0;
    const nameB = enc(name);
    const crc = crc32(data);
    const lh = Buffer.alloc(30);
    lh.writeUInt32LE(0x04034b50, 0); lh.writeUInt16LE(20, 4); lh.writeUInt16LE(0, 6);
    lh.writeUInt16LE(method, 8); lh.writeUInt16LE(0, 10); lh.writeUInt16LE(0, 12);
    lh.writeUInt32LE(crc, 14); lh.writeUInt32LE(stored.length, 18); lh.writeUInt32LE(data.length, 22);
    lh.writeUInt16LE(nameB.length, 26); lh.writeUInt16LE(0, 28);
    parts.push(lh, nameB, stored);
    const ch = Buffer.alloc(46);
    ch.writeUInt32LE(0x02014b50, 0); ch.writeUInt16LE(20, 4); ch.writeUInt16LE(20, 6);
    ch.writeUInt16LE(0, 8); ch.writeUInt16LE(method, 10); ch.writeUInt16LE(0, 12); // ⚠ central: flags@8, method@10
    ch.writeUInt32LE(crc, 16); ch.writeUInt32LE(stored.length, 20); ch.writeUInt32LE(data.length, 24);
    ch.writeUInt16LE(nameB.length, 28); ch.writeUInt16LE(0, 30); ch.writeUInt16LE(0, 32);
    ch.writeUInt16LE(0, 34); ch.writeUInt16LE(0, 36); ch.writeUInt32LE(0, 38);
    ch.writeUInt32LE(off, 42);
    central.push(ch, nameB);
    off += lh.length + nameB.length + stored.length;
  }
  const cd = Buffer.concat(central);
  const eocd = Buffer.alloc(22);
  eocd.writeUInt32LE(0x06054b50, 0);
  eocd.writeUInt16LE(entries.length, 8); eocd.writeUInt16LE(entries.length, 10);
  eocd.writeUInt32LE(cd.length, 12);
  eocd.writeUInt32LE(off, 16);
  return Buffer.concat([...parts, cd, eocd]);
}

let passed = 0;
function t(name, fn) {
  try { fn(); passed++; console.log("  PASS " + name); }
  catch (e) { console.log("  FAIL " + name + " — " + (e.message || e)); process.exitCode = 1; }
}

/* ---- xlsx ---- */
t("xlsx: 共享串 + 内联串 + 数字都提取, 行内 | 分隔", () => {
  const ss = `<?xml version="1.0"?><sst xmlns="x"><si><t>问题</t></si><si><r><t>分批</t></r><r><t>发货</t></r></si></sst>`;
  const sheet = `<?xml version="1.0"?><worksheet><sheetData>
    <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1"><v>3.14</v></c></row>
    <row r="2"><c r="A2" t="s"><v>1</v></c><c r="B2" t="inlineStr"><is><t>支持退货吗</t></is></c></row>
  </sheetData></worksheet>`;
  const zip = makeZip([["xl/sharedStrings.xml", ss], ["xl/worksheets/sheet1.xml", sheet]]);
  const r = extractDocText("价目表.xlsx", zip);
  assert.strictEqual(r.kind, "xlsx");
  assert.ok(r.text.includes("问题 | 3.14"), "行1: " + r.text);
  assert.ok(r.text.includes("分批发货 | 支持退货吗"), "富文本拼接+内联串: " + r.text);
});

t("xlsx: 多 sheet 按序号拼接", () => {
  const s1 = `<worksheet><sheetData><row><c t="inlineStr"><is><t>表1</t></is></c></row></sheetData></worksheet>`;
  const s2 = `<worksheet><sheetData><row><c t="inlineStr"><is><t>表2</t></is></c></row></sheetData></worksheet>`;
  const zip = makeZip([["xl/worksheets/sheet10.xml", s2], ["xl/worksheets/sheet2.xml", s1]]);
  const r = extractDocText("a.xlsx", zip);
  assert.ok(r.text.indexOf("表1") < r.text.indexOf("表2"), "序号排序 (sheet2 < sheet10): " + r.text);
});

/* ---- docx ---- */
t("docx: 段落转行, 制表符保留, 实体解码", () => {
  const doc = `<?xml version="1.0"?><w:document><w:body>
    <w:p><w:r><w:t>营业时间</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>9:00-18:00</w:t></w:r></w:p>
    <w:p><w:r><w:t>价格 &lt;100 元</w:t></w:r></w:p>
  </w:body></w:document>`;
  const zip = makeZip([["word/document.xml", doc]]);
  const r = extractDocText("说明.docx", zip);
  assert.ok(r.text.includes("营业时间\t9:00-18:00"), r.text);
  assert.ok(r.text.includes("价格 <100 元"), r.text);
});

/* ---- pptx ---- */
t("pptx: 逐张切片, a:t 文本按行拼", () => {
  const s1 = `<p:sld><p:cSld><a:t>第一页标题</a:t><a:t>副标题</a:t></p:cSld></p:sld>`;
  const s2 = `<p:sld><p:cSld><a:t>第二页内容</a:t></p:cSld></p:sld>`;
  const zip = makeZip([["ppt/slides/slide1.xml", s1], ["ppt/slides/slide2.xml", s2]]);
  const r = extractDocText("课件.pptx", zip);
  assert.ok(r.text.includes("第一页标题\n副标题"), r.text);
  assert.ok(r.text.includes("第二页内容"), r.text);
});

/* ---- pdf ---- */
t("pdf: FlateDecode 流 Tj/TJ 双形态提取, 图像流被质量门滤掉", () => {
  const textStream = zlib.deflateSync(Buffer.from(
    "BT /F1 12 Tf 72 720 Td (Weekly report: fixtures ready) Tj " +
    "[(Cost is ) -250 (19.8 CNY)] TJ ET", "latin1"));
  const binStream = zlib.deflateSync(Buffer.from([0, 1, 2, 3, 255, 254, 200, 100, 30, 40, 50]));
  const pdf = Buffer.concat([
    Buffer.from("%PDF-1.4\n"),
    Buffer.from("1 0 obj<</Length " + textStream.length + ">>stream\n"), textStream, Buffer.from("\nendstream\n"),
    Buffer.from("2 0 obj<</Length " + binStream.length + ">>stream\n"), binStream, Buffer.from("\nendstream\n"),
    Buffer.from("trailer<</Root 1 0 R>>\n%%EOF"),
  ]);
  const r = extractDocText("报价单.pdf", pdf);
  assert.ok(r.text.includes("Weekly report: fixtures ready"), r.text);
  assert.ok(r.text.includes("Cost is 19.8 CNY"), r.text);
  assert.ok(!r.text.includes("\u0000"), "二进制流不得混入");
});

/* ---- txt/编码闸 ---- */
t("txt: UTF-8 直读, BOM 剥掉", () => {
  const r = extractDocText("faq.txt", Buffer.from("\uFEFF你好，欢迎咨询。\n第二行", "utf8"));
  assert.ok(r.text.startsWith("你好"), r.text);
});
t("txt: 非 UTF-8 (假 GBK) 必须拒, 报编码提示", () => {
  const gbkish = Buffer.from("中文测试".repeat(60), "latin1"); // latin1 存中文=乱码字节
  assert.throws(() => extractDocText("gbk.txt", gbkish), /UTF-8|编码/);
});

/* ---- 闸门 ---- */
t("扩展闸: .exe 直接拒, 报支持列表", () => {
  assert.throws(() => extractDocText("bad.exe", Buffer.from("MZ")), /不支持的文件类型/);
});
t("炸弹闸: 解压后超限拒掉 (深缩水 zip: 压缩后小, 解压 9MB)", () => {
  const big = Buffer.alloc(9 * 1024 * 1024, 0x41); // 9MB 全 A → deflate 后 ~9KB
  const zip = makeZip([["word/document.xml", big]], true);
  assert.ok(zip.length < 1024 * 1024, "夹具本身必须小于 1MB, 否则测的还是体积闸: " + zip.length);
  assert.throws(() => extractDocText("bomb.docx", zip), /过大|拒绝/);
});
t("损坏 zip: 明确报错而非崩溃", () => {
  assert.throws(() => extractDocText("broken.xlsx", Buffer.from("PK\x03\x04 not really")), /zip|损坏|有效/);
});

/* ---- readZip 基础 ---- */
t("readZip: 名称/内容往返一致", () => {
  const zip = makeZip([["a/b.txt", "hello"], ["c.xml", "<x>1</x>"]]);
  const files = readZip(zip);
  assert.strictEqual(files.get("a/b.txt").toString("utf8"), "hello");
  assert.strictEqual(files.get("c.xml").toString("utf8"), "<x>1</x>");
});

console.log(`\n${passed} 项通过${process.exitCode ? " (有失败)" : ", 全绿"}`);
