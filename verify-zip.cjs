// 5.7.5 热更 zip 三重校验 (Node, 字节级, 无 PowerShell 编码坑)
// 用法: node verify-zip.cjs <安装包> <zip>
// [1] 中央目录条目名(UTF-8) == 微客AI助手_setup.exe
// [2] gpFlag bit11 (0x800) 置位 (本地头 offset6 + 中央头 offset8)
// [3] 解压内容 sha256 == 安装包 sha256
const fs = require("fs"), zlib = require("zlib"), crypto = require("crypto");
const INS = process.argv[2], ZP = process.argv[3];
const EXPECT = "微客AI助手_setup.exe";
const zip = fs.readFileSync(ZP);
const sha = f => crypto.createHash("sha256").update(f).digest("hex");
const instHash = sha(fs.readFileSync(INS));

// EOCD 反向找中央目录
let eocd = -1;
for (let i = zip.length - 22; i >= 0 && i > zip.length - 66000; i--)
  if (zip.readUInt32LE(i) === 0x06054b50) { eocd = i; break; }
if (eocd < 0) { console.log("EOCD NOT FOUND => ALL FAIL"); process.exit(1); }
const cdCount = zip.readUInt16LE(eocd + 10);
let off = zip.readUInt32LE(eocd + 16);

let okName=false, okEfs=true, contentSha="";
for (let n = 0; n < cdCount; n++) {
  if (zip.readUInt32LE(off) !== 0x02014b50) { console.log("bad central sig"); break; }
  const flag = zip.readUInt16LE(off + 8);              // 中央目录 gpFlag @ off+8
  const method = zip.readUInt16LE(off + 10);
  const nameLen = zip.readUInt16LE(off + 28);
  const extraLen = zip.readUInt16LE(off + 30);
  const cmtLen = zip.readUInt16LE(off + 32);
  const lho = zip.readUInt32LE(off + 42);
  const name = zip.slice(off + 46, off + 46 + nameLen).toString("utf8");
  if (name === EXPECT) okName = true;
  if ((flag & 0x800) === 0) okEfs = false;
  // 本地头 gpFlag @ lho+6
  if ((zip.readUInt16LE(lho + 6) & 0x800) === 0) okEfs = false;
  // 解压内容
  const lnl = zip.readUInt16LE(lho + 26), lel = zip.readUInt16LE(lho + 28);
  const dataStart = lho + 30 + lnl + lel;
  const compSize = zip.readUInt32LE(off + 20);
  const raw = zip.slice(dataStart, dataStart + compSize);
  const data = method === 8 ? zlib.inflateRawSync(raw) : (method === 0 ? raw : null);
  contentSha = sha(data);
  off += 46 + nameLen + extraLen + cmtLen;
}
console.log("[1] 条目名 UTF-8 正确 =", okName ? "PASS" : "FAIL", "(count=" + cdCount + ")");
console.log("[2] UTF-8 EFS 0x800 =", okEfs ? "PASS" : "FAIL");
console.log("[3] 解压内容 sha =", contentSha.slice(0,12), "安装包 sha =", instHash.slice(0,12), "=>", contentSha === instHash ? "PASS" : "FAIL");
const all = okName && okEfs && contentSha === instHash;
console.log("=== ZIP 三重校验:", all ? "ALL PASS" : "FAIL", "===");
process.exit(all ? 0 : 1);
