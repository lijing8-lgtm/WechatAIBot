// doc_parse.js — 知识文档纯文本提取 (2026-10-01 老板令「知识库文档解析对齐微客AI助手」)
//   能力与桌面端 media.rs extract_*(pdf/docx/xlsx/pptx/txt) 对齐, 但云端零新依赖:
//   zip 用内建 zlib 手解 (OOXML 三兄弟 xlsx/docx/pptx 都是 zip+XML), pdf 走 FlateDecode 流提取,
//   txt/md/csv 直接用 Node 自带 utf8 (残留替换字符过多时提示转 UTF-8)。
//   只做"提取文本", 不做 LLM/OCR —— 提炼 Q&A 是调用方 (server.js /internal/gzh/parse-doc) 的事。
//   安全: 解压防 zip-bomb (单文件 8MB / 总量 32MB 上限), 全部在内存, 不落盘。
const zlib = require("zlib");

/* ---------------- 极简 ZIP 读取器 (stored + deflate) ---------------- */
function readZip(buf) {
  // EOCD 从尾部往前扫 (注释最长 64KB)
  const EOCD = 0x06054b50;
  let eocd = -1;
  const min = Math.max(0, buf.length - 22 - 65536);
  for (let i = buf.length - 22; i >= min; i--) {
    if (buf.readUInt32LE(i) === EOCD) { eocd = i; break; }
  }
  if (eocd < 0) throw new Error("不是有效的 Office 文件 (zip 结构缺失)");
  const cdCount = buf.readUInt16LE(eocd + 10);
  let off = buf.readUInt32LE(eocd + 16);
  const files = new Map();
  let totalOut = 0;
  for (let i = 0; i < cdCount; i++) {
    if (off + 46 > buf.length || buf.readUInt32LE(off) !== 0x02014b50) break;
    const method = buf.readUInt16LE(off + 10);
    const compSize = buf.readUInt32LE(off + 20);
    const nameLen = buf.readUInt16LE(off + 28);
    const extraLen = buf.readUInt16LE(off + 30);
    const cmtLen = buf.readUInt16LE(off + 32);
    const lho = buf.readUInt32LE(off + 42);
    const name = buf.slice(off + 46, off + 46 + nameLen).toString("utf8");
    // 数据起点必须从 local header 重算 (local extra 长度可能与 central 不同)
    const lnameLen = buf.readUInt16LE(lho + 26);
    const lextraLen = buf.readUInt16LE(lho + 28);
    const dataOff = lho + 30 + lnameLen + lextraLen;
    const raw = buf.slice(dataOff, dataOff + compSize);
    let data;
    if (method === 0) data = raw;
    else if (method === 8) data = zlib.inflateRawSync(raw);
    else throw new Error(`不支持的压缩方式 ${method} (${name})`);
    totalOut += data.length;
    if (data.length > 8 * 1024 * 1024 || totalOut > 32 * 1024 * 1024) throw new Error("文件解压后过大, 已拒绝");
    files.set(name, data);
    off += 46 + nameLen + extraLen + cmtLen;
  }
  if (!files.size) throw new Error("zip 目录为空 (文件可能损坏)");
  return files;
}

/* ---------------- XML 小工具 ---------------- */
function decodeEntities(s) {
  return String(s)
    .replace(/&#x([0-9a-fA-F]+);/g, (_, h) => String.fromCodePoint(parseInt(h, 16)))
    .replace(/&#(\d+);/g, (_, d) => String.fromCodePoint(parseInt(d, 10)))
    .replace(/&lt;/g, "<").replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"').replace(/&apos;/g, "'")
    .replace(/&amp;/g, "&");
}
function stripTags(xml) {
  return String(xml).replace(/<[^>]*>/g, "");
}
function collectTexts(body, re) {
  const out = [];
  let m;
  while ((m = re.exec(body))) out.push(decodeEntities(m[1]));
  return out.join("");
}
function stripCdata(s) { return String(s).replace(/^\s*<!\[CDATA\[([\s\S]*?)\]\]>\s*$/, "$1"); }

/* ---------------- xlsx (sharedStrings + worksheets) ---------------- */
function extractXlsx(buf) {
  const files = readZip(buf);
  const shared = [];
  const ssXml = files.get("xl/sharedStrings.xml");
  if (ssXml) {
    const xml = ssXml.toString("utf8");
    const siRe = /<si\b[^>]*>([\s\S]*?)<\/si>/g;
    let m;
    while ((m = siRe.exec(xml))) {
      // 富文本 run 拼接 (一个 <si> 内可能有多个 <r><t>)
      shared.push(collectTexts(m[1], /<t\b[^>]*>([\s\S]*?)<\/t>/g));
    }
  }
  const lines = [];
  const sheetNames = [...files.keys()]
    .filter((n) => /^xl\/worksheets\/sheet\d+\.xml$/.test(n))
    .sort((a, b) => parseInt(a.match(/(\d+)/)[1], 10) - parseInt(b.match(/(\d+)/)[1], 10));
  for (const sn of sheetNames) {
    const xml = files.get(sn).toString("utf8");
    const rowRe = /<row\b[^>]*>([\s\S]*?)<\/row>/g;
    let rm;
    while ((rm = rowRe.exec(xml))) {
      const cells = [];
      const cRe = /<c\b([^>]*)>([\s\S]*?)<\/c>/g;
      let cm;
      while ((cm = cRe.exec(rm[1]))) {
        const attrs = cm[1], body = cm[2];
        const t = (attrs.match(/\bt="([^"]+)"/) || [])[1];
        let v = "";
        if (t === "inlineStr") {
          v = collectTexts(body, /<t\b[^>]*>([\s\S]*?)<\/t>/g);
        } else {
          const vm = body.match(/<v\b[^>]*>([\s\S]*?)<\/v>/);
          if (vm) v = (t === "s") ? (shared[Number(vm[1])] || "") : decodeEntities(vm[1]);
        }
        if (String(v).trim() !== "") cells.push(String(v).trim());
      }
      if (cells.length) lines.push(cells.join(" | "));
    }
  }
  return lines.join("\n");
}

/* ---------------- docx (word/document.xml) ---------------- */
function extractDocx(buf) {
  const files = readZip(buf);
  const doc = files.get("word/document.xml");
  if (!doc) throw new Error("docx 结构异常: 缺 word/document.xml");
  let xml = doc.toString("utf8");
  xml = xml.replace(/<w:tab\b[^>]*\/>/g, "\t").replace(/<\/w:p>/g, "\n").replace(/<\/w:tc>/g, " | ");
  const text = decodeEntities(stripTags(xml));
  return text.replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n");
}

/* ---------------- pptx (ppt/slides/slideN.xml) ---------------- */
function extractPptx(buf) {
  const files = readZip(buf);
  const slides = [...files.keys()]
    .filter((n) => /^ppt\/slides\/slide\d+\.xml$/.test(n))
    .sort((a, b) => parseInt(a.match(/(\d+)/)[1], 10) - parseInt(b.match(/(\d+)/)[1], 10));
  const parts = [];
  for (const sn of slides) {
    const xml = files.get(sn).toString("utf8");
    const texts = [];
    const re = /<a:t\b[^>]*>([\s\S]*?)<\/a:t>/g;
    let m;
    while ((m = re.exec(xml))) texts.push(decodeEntities(m[1]));
    if (texts.length) parts.push(texts.join("\n"));
  }
  return parts.join("\n\n");
}

/* ---------------- pdf (FlateDecode 流 + Tj/TJ 文本操作符) ---------------- */
function unescapePdfString(s) {
  let out = "";
  for (let i = 0; i < s.length; i++) {
    const c = s[i];
    if (c !== "\\") { out += c; continue; }
    const n = s[++i];
    if (n === "n") out += "\n";
    else if (n === "r") out += "\r";
    else if (n === "t") out += "\t";
    else if (n === "b" || n === "f") out += " ";
    else if (n === "(" || n === ")" || n === "\\") out += n;
    else if (n >= "0" && n <= "7") {
      // 八进制 \ddd (最长 3 位)
      let oct = n;
      while (oct.length < 3 && s[i + 1] >= "0" && s[i + 1] <= "7") oct += s[++i];
      out += String.fromCharCode(parseInt(oct, 8));
    } else if (n === "\n") { /* 续行 */ }
    else out += n;
  }
  return out;
}
// 质量启发: 可打印 ASCII + CJK 的占比; 字体编码错乱流会给出大量控制字符
function printableRatio(s) {
  if (!s.length) return 0;
  let good = 0;
  for (const ch of s) {
    const c = ch.codePointAt(0);
    if (c >= 0x20 && c <= 0x7e) good++;
    else if (c >= 0x4e00 && c <= 0x9fff) good++;   // CJK 常用
    else if (c >= 0x3000 && c <= 0x30ff) good++;   // CJK 标点/假名
    else if (c === 0x0a || c === 0x0d || c === 0x09) good++;
  }
  return good / [...s].length;
}
function extractPdf(buf) {
  const rawStr = buf.toString("latin1");
  const out = [];
  const re = /stream\r?\n([\s\S]*?)\r?\nendstream/g;
  let m;
  while ((m = re.exec(rawStr))) {
    const raw = Buffer.from(m[1], "latin1");
    let data = null;
    try { data = zlib.inflateSync(raw); } catch (_) {
      try { data = zlib.inflateRawSync(raw); } catch (_) { data = null; }
    }
    // 未压缩流也允许 (部分生成器直接写明文), 但二进制图像流会被质量门滤掉
    const cs = (data || raw).toString("latin1");
    const parts = [];
    const tjRe = /\(((?:[^()\\]|\\.)*)\)\s*T[jJ]/g;
    let tj;
    while ((tj = tjRe.exec(cs))) parts.push(unescapePdfString(tj[1]));
    const arrRe = /\[((?:[^\]\\]|\\.)*)\]\s*TJ/g;
    let ta;
    while ((ta = arrRe.exec(cs))) {
      let line = "";
      const strRe = /\(((?:[^()\\]|\\.)*)\)/g;
      let st;
      while ((st = strRe.exec(ta[1]))) line += unescapePdfString(st[1]);
      if (line) parts.push(line);
    }
    const text = parts.join("");
    if (text && printableRatio(text) > 0.6) out.push(text);
  }
  return out.join("\n");
}

/* ---------------- txt / md / csv ---------------- */
function extractPlain(buf) {
  let s = buf.toString("utf8");
  if (s.charCodeAt(0) === 0xfeff) s = s.slice(1);
  // GBK 等非 UTF-8 文本会产出大量 U+FFFD: 与其喂给 LLM 乱码, 直接让用户另存为 UTF-8
  const bad = (s.match(/\uFFFD/g) || []).length;
  if (bad > 20 && bad / Math.max(s.length, 1) > 0.01) {
    throw new Error("文件不是 UTF-8 编码 (疑似 GBK/ANSI), 请另存为 UTF-8 或用 Excel/Word 重新导出");
  }
  return s;
}

const EXT_LIMIT = { xlsx: 3, docx: 3, pptx: 3, pdf: 3, txt: 0.5, md: 0.5, csv: 1 }; // MB
const SUPPORTED = Object.keys(EXT_LIMIT);

// 统一入口: filename → { ok, text, kind } ; 不支持的扩展/超限/损坏抛 Error
function extractDocText(filename, buf) {
  const m = String(filename || "").toLowerCase().match(/\.([a-z0-9]+)$/);
  const ext = m ? m[1] : "";
  if (!EXT_LIMIT.hasOwnProperty(ext)) {
    throw new Error(`不支持的文件类型 .${ext || "?"} (支持: ${SUPPORTED.map((e) => "." + e).join(" / ")})`);
  }
  if (buf.length > EXT_LIMIT[ext] * 1024 * 1024) {
    throw new Error(`文件超过 ${EXT_LIMIT[ext]}MB 上限`);
  }
  let text;
  if (ext === "xlsx") text = extractXlsx(buf);
  else if (ext === "docx") text = extractDocx(buf);
  else if (ext === "pptx") text = extractPptx(buf);
  else if (ext === "pdf") text = extractPdf(buf);
  else text = extractPlain(buf);
  return { ok: true, text: String(text || "").trim(), kind: ext };
}

module.exports = { extractDocText, readZip, decodeEntities, printableRatio, SUPPORTED, EXT_LIMIT };
