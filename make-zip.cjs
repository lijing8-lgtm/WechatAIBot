// 5.7.5 热更 zip 出包 (纯 Node Buffer, 不引依赖; CRC32 手写, 名字 UTF-8 + EFS bit=0x800)
// 用法: node make-zip.js <安装包绝对路径> <输出zip绝对路径>
// 铁律(updater.rs:175 + 报告 §11): 条目名=微客AI助手_setup.exe, gpFlag 含 0x800, 内容字节一致。
const fs = require("fs");
const zlib = require("zlib");

const SRC = process.argv[2];
const OUT = process.argv[3];
if (!SRC || !OUT) { console.error("need <installer> <outzip>"); process.exit(2); }

const buf = fs.readFileSync(SRC);
const NAME = "微客AI助手_setup.exe";
const NAME_BYTES = Buffer.from(NAME, "utf8");

function crc32(data) {
  let c, table = crc32.table || (crc32.table = (() => {
    const t = new Uint32Array(256);
    for (let i = 0; i < 256; i++) { c = i; for (let k = 0; k < 8; k++) c = (c & 1) ? (0xEDB88320 ^ (c >>> 1)) : (c >>> 1); t[i] = c >>> 0; }
    return t;
  })());
  c = 0xFFFFFFFF;
  for (let i = 0; i < data.length; i++) c = table[(c ^ data[i]) & 0xFF] ^ (c >>> 8);
  return (c ^ 0xFFFFFFFF) >>> 0;
}
const crc = crc32(buf);
const comp = zlib.deflateRawSync(buf, { level: 9 }); // deflate raw, 体积≈安装包
const useComp = comp.length < buf.length;
const payload = useComp ? comp : buf;
const method = useComp ? 8 : 0;
const gpFlag = 0x0800; // 仅 UTF-8 EFS, 不用 data descriptor

function u16(n) { const b = Buffer.alloc(2); b.writeUInt16LE(n >>> 0, 0); return b; }
function u32(n) { const b = Buffer.alloc(4); b.writeUInt32LE(n >>> 0, 0); return b; }

const local = Buffer.concat([
  Buffer.from([0x50,0x4B,0x03,0x04]),
  u16(20), u16(gpFlag), u16(method), u16(0), u16(0),
  u32(crc), u32(payload.length), u32(buf.length),
  u16(NAME_BYTES.length), u16(0), NAME_BYTES, payload
]);
const localOffset = 0;

const central = Buffer.concat([
  Buffer.from([0x50,0x4B,0x01,0x02]),
  u16(20), u16(20), u16(gpFlag), u16(method), u16(0), u16(0),
  u32(crc), u32(payload.length), u32(buf.length),
  u16(NAME_BYTES.length), u16(0), u16(0), u16(0), u16(0), u32(0), u32(localOffset),
  NAME_BYTES
]);
const centralOffset = local.length;
const eocd = Buffer.concat([
  Buffer.from([0x50,0x4B,0x05,0x06]),
  u16(0), u16(0), u16(1), u16(1),
  u32(central.length), u32(centralOffset), u16(0)
]);

fs.writeFileSync(OUT, Buffer.concat([local, central, eocd]));
console.log("ZIP name=" + NAME + " method=" + method + " crc=" + crc.toString(16)
  + " raw=" + buf.length + " deflated=" + payload.length + " efs=0x800 out=" + OUT);
process.exit(0);
