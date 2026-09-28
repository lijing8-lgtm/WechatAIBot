// v5.8.15 website/version.json 生成器
// 教训 (9/14 事故): sha 手抄会错 1 个字符 → 客户端防篡改闸正确拒绝 → 客户升级失败。
// 所以这里 sha256 **由 zip 文件现算**, 全程零手抄; 写完再读回逐字符对账。
const fs = require('fs');
const path = require('path');
const crypto = require('crypto');

const root = path.join(__dirname, '..');
const zipRel = 'release_artifacts/WeikeAI-v5.8.15-setup-20260914-1250.zip';
const zipAbs = path.join(root, zipRel);
if (!fs.existsSync(zipAbs)) { console.log('FAIL: zip missing ' + zipAbs); process.exit(1); }
const sha = crypto.createHash('sha256').update(fs.readFileSync(zipAbs)).digest('hex');

const obj = {
  version: '5.8.15',
  url: 'https://dingdang.asia/microai/downloads/WeikeAI-v5.8.15-setup.zip',
  sha256: sha,
  changelog: 'v5.8.15 更新：顶栏新增「主页」一键返回入口，侧栏也补上主页按钮，在任意页面都能快速回到运行状态页；同时修复主页按钮图标显示不全的问题。',
  mandatory: false,
};
const out = path.join(root, 'website', 'version.json');
fs.writeFileSync(out, JSON.stringify(obj, null, 4) + '\n', 'utf8');

// read back + compare (code compare, never eyeball)
const back = JSON.parse(fs.readFileSync(out, 'utf8'));
const okSha = back.sha256 === sha;
const okVer = back.version === '5.8.15';
const okUrl = back.url.endsWith('WeikeAI-v5.8.15-setup.zip');
console.log('zip=' + zipRel);
console.log('computed sha256=' + sha);
console.log('json     sha256=' + back.sha256);
console.log('SHA_FIELD_MATCH=' + okSha + ' VERSION_OK=' + okVer + ' URL_OK=' + okUrl);
console.log(okSha && okVer && okUrl ? 'VERSION_JSON_OK' : 'VERSION_JSON_FAILED');
