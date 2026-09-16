// 分析 wav: 分段 RMS, 判断是"真语音"还是"爆音/静音/载波"
import { readFileSync } from "node:fs";
for (const f of process.argv.slice(2)) {
  const buf = readFileSync(f);
  if (buf.toString("ascii", 0, 4) !== "RIFF") { console.log(f, "非 wav"); continue; }
  let fmtPos = buf.indexOf("fmt ");
  const channels = buf.readUInt16LE(fmtPos + 10);
  const rate = buf.readUInt32LE(fmtPos + 12);
  const bits = buf.readUInt16LE(fmtPos + 22);
  let dataPos = buf.indexOf("data");
  const dataLen = buf.readUInt32LE(dataPos + 4);
  const start = dataPos + 8;
  const bytesPerSample = bits / 8;
  const samples = Math.floor(dataLen / bytesPerSample);
  const durSec = samples / channels / rate;
  console.log(`\n=== ${f} ===`);
  console.log(`ch=${channels} rate=${rate} bits=${bits} dur=${durSec.toFixed(2)}s samples=${samples}`);

  // 每 250ms 一段 RMS, 看能量分布
  const segLen = Math.floor(rate * 0.25) * channels;
  const segs = Math.ceil(samples / segLen);
  const out = [];
  let zeroRuns = 0, curZero = 0;
  for (let s = 0; s < segs; s++) {
    let sum = 0, n = 0, pk = 0;
    for (let i = s * segLen; i < Math.min((s + 1) * segLen, samples); i++) {
      const v = bits === 16 ? buf.readInt16LE(start + i * 2) : buf.readInt8(start + i);
      sum += v * v; n++;
      if (Math.abs(v) > pk) pk = Math.abs(v);
      if (v === 0) { curZero++; } else { if (curZero > zeroRuns) zeroRuns = curZero; curZero = 0; }
    }
    const rms = Math.sqrt(sum / Math.max(n, 1));
    out.push(Math.round(rms));
  }
  console.log("分段RMS(每250ms):", out.join(" "));
  const max = Math.max(...out), min = Math.min(...out);
  const nonZero = out.filter(x => x > 50).length;
  console.log(`max=${max} min=${min} 有声段=${nonZero}/${segs} 最长连续静音=${zeroRuns}样本`);
  const clipped = out.filter(x => x > 30000).length;
  if (clipped > segs * 0.5) console.log("⚠️ 过半段落接近满量程 → 疑似爆音/失真");
  if (nonZero < segs * 0.15) console.log("⚠️ 几乎全静音 → 桥无信号");
  if (nonZero > segs * 0.3 && clipped < segs * 0.3) console.log("→ 波形有起伏, 像正常语音");
}
