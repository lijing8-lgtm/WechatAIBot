// v5.8.14 官网版本号同步: 页脚整句 + 裸 5.8.12 -> 5.8.14 (二进制替换, 保行尾零污染)
const fs = require('fs');
const path = require('path');
const root = path.join(__dirname, '..', 'website');
const phraseFrom = Buffer.from('v5.8.12 · 9 月 13 日更新', 'utf8');
const phraseTo = Buffer.from('v5.8.14 · 9 月 14 日更新', 'utf8');
const verFrom = Buffer.from('5.8.12', 'utf8');
const verTo = Buffer.from('5.8.14', 'utf8');
function walk(d) {
  for (const e of fs.readdirSync(d, { withFileTypes: true })) {
    const p = path.join(d, e.name);
    if (e.isDirectory()) { walk(p); continue; }
    if (!e.name.endsWith('.html')) continue;
    let b = fs.readFileSync(p);
    const orig = b;
    b = Buffer.from(b.toString('latin1').split(phraseFrom.toString('latin1')).join(phraseTo.toString('latin1')), 'latin1');
    b = Buffer.from(b.toString('latin1').split(verFrom.toString('latin1')).join(verTo.toString('latin1')), 'latin1');
    if (!b.equals(orig)) { fs.writeFileSync(p, b); console.log('updated', path.relative(root, p)); }
  }
}
walk(root);
console.log('DONE');
