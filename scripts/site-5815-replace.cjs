// v5.8.15 官网版本号同步: 裸 5.8.14 -> 5.8.15 (二进制替换, 保行尾零污染)
// 注意: 本次发布与 5.8.14 同一天 (9/14), 所以页脚日期 "9 月 14 日更新" 不变, 只换版本号
const fs = require('fs');
const path = require('path');
const root = path.join(__dirname, '..', 'website');
const from = '5.8.14';
const to = '5.8.15';
function walk(d) {
  for (const e of fs.readdirSync(d, { withFileTypes: true })) {
    const p = path.join(d, e.name);
    if (e.isDirectory()) { walk(p); continue; }
    if (!e.name.endsWith('.html')) continue;
    let b = fs.readFileSync(p);
    const orig = b;
    b = Buffer.from(b.toString('latin1').split(from).join(to), 'latin1');
    if (!b.equals(orig)) {
      fs.writeFileSync(p, b);
      const n = orig.toString('latin1').split(from).length - 1;
      console.log('updated(' + n + ')', path.relative(root, p));
    }
  }
}
walk(root);
// verification: zero residual 5.8.14 in html, and 5.8.15 present in 14 pages
let files = 0, left = 0;
function check(d) {
  for (const e of fs.readdirSync(d, { withFileTypes: true })) {
    const p = path.join(d, e.name);
    if (e.isDirectory()) { check(p); continue; }
    if (!e.name.endsWith('.html')) continue;
    const s = fs.readFileSync(p).toString('latin1');
    if (s.includes(from)) left++;
    if (s.includes(to)) files++;
  }
}
check(root);
console.log('PAGES_WITH_5815=' + files + ' RESIDUAL_5814=' + left);
console.log(left === 0 ? 'SITE_REPLACE_OK' : 'SITE_REPLACE_FAILED');
