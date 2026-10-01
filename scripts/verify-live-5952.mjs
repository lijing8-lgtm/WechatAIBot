// 5.9.52 公网部署独立终验: 不信任 release.ps1 自检, 从公网拉真实字节逐项复核。
//   ① version.json 公网=本地逐字节 ② Ed25519 独立验签(公钥 SPKI 封装, 签名输入=sha256 hex ASCII)
//   ③ 公网 zip 全量下载 sha256 对钉清单 ④ 下载 URL 探针 ⑤ 官网首页版本渲染
import crypto from "crypto";
import fs from "fs";

const PUB_HEX = "71e402afe38e126b1a0387052812a53ef8e845214bb72e5b2e917e650fe9c530";
const SPKI = Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), Buffer.from(PUB_HEX, "hex")]);
const pubKey = crypto.createPublicKey({ key: SPKI, format: "der", type: "spki" });
let fail = 0;
const t = (name, ok, extra = "") => { console.log((ok ? "PASS" : "FAIL"), name, extra); if (!ok) fail++; };

// ① version.json
const live = await (await fetch("https://dingdang.asia/microai/version.json?t=" + Date.now())).text();
const local = fs.readFileSync("D:/minimax_backup/workspace/WechatAIBot-Rust/release-artifacts/version.json", "utf8");
t("version.json 公网=本地逐字节", live === local, `公网${live.length}B 本地${local.length}B`);
const j = JSON.parse(live);
t("version=5.9.52", j.version === "5.9.52", j.version);

// ② Ed25519 独立验签
const sha = String(j.sha256).trim().toLowerCase();
const sig = Buffer.from(j.sig, "base64");
const okSig = crypto.verify(null, Buffer.from(sha, "ascii"), pubKey, sig);
t("Ed25519 验签(签名输入=sha256 hex ASCII)", okSig, `sha=${sha.slice(0, 12)}… sig=${sig.length}B`);

// ③ 公网 zip 全量下载对钉
const zipUrl = j.url || j.download_url || j.downloadUrl;
console.log("下载字段 url =", zipUrl);
const resp = await fetch(zipUrl + (zipUrl.includes("?") ? "&" : "?") + "t=" + Date.now());
const len = Number(resp.headers.get("content-length"));
t("zip HTTP 200", resp.status === 200, `status=${resp.status}`);
const buf = Buffer.from(await resp.arrayBuffer());
t("zip Content-Length 一致", len === buf.length, `${len} vs ${buf.length}`);
const liveSha = crypto.createHash("sha256").update(buf).digest("hex");
t("公网 zip sha256 = 清单 sha256", liveSha === sha, liveSha);
const localZip = fs.readFileSync("D:/minimax_backup/workspace/WechatAIBot-Rust/release_artifacts/WeikeAI-v5.9.52-setup.zip");
const localSha = crypto.createHash("sha256").update(localZip).digest("hex");
t("公网 zip sha256 = 本地 zip sha256", liveSha === localSha, localSha);

// ⑤ 官网首页渲染
const home = await (await fetch("https://dingdang.asia/microai/?t=" + Date.now())).text();
t("官网首页渲染 5.9.52", home.includes("5.9.52"), `出现${home.split("5.9.52").length - 1}处`);
t("官网首页无 5.9.47 残留", !home.includes("5.9.47"));

console.log(fail === 0 ? "\n=== 公网终验 ALL PASS ===" : `\n=== ${fail} 项 FAIL ===`);
process.exit(fail ? 1 : 0);
