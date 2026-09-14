// /opt/wechatbot-ai/src/license_gate.js — v5.8.18 到期硬闸的判定核心
//
// 老板 9/14 令: "到期需要强制停止 AI 回复"。
//   旧口径 active=false 只是"降级成未激活档 (500/月, 150/天)" → 到期的客户照样能一直白拿
//   回复, 等于"到期不停服"。
//
// ⚠ 这个判定决定"客户还能不能用", 两个方向都会出事, 所以单独成文件 + 单独单测:
//     · 该停不停  → 到期客户继续白拿服务 (老板要修的正是这个);
//     · 不该停却停 → 鉴权服务抖一下, 全体**付费**客户回复一起停摆, 客户会认为软件坏了。
//   因此边界只有一条: **只认 auth 给出的确定答复 (good===true)**。
//   查不通 (good=false) 一律放行, 退回既有的额度路径 —— 那是"少赚一点", 不是"服务崩了"。
//
// 与客户端契约 (改这里必须同步 src-tauri/src/limits.rs):
//   · 状态码 402 而不是 403/401: 客户端把 401/403 当"令牌失效"去作废+重登+重试,
//     用 403 会引发无谓的重登风暴; 402 语义天然就是"需要付费"。
//   · 文案里绝不能出现 401 / 403 / "令牌" / "unauthorized" —— 客户端靠这些子串判认证失败。
//   · error 固定为 "license_expired" (客户端靠它识别并本地停发)。

/** 授权状态: "active" | "inactive" | "unknown"(判不了, 不得停发) */
function licenseStateOf(planActive) {
  if (!planActive || planActive.good !== true) return "unknown";
  return planActive.active === true ? "active" : "inactive";
}

/**
 * 硬停判定。返回 null = 放行; 返回 {reason, message} = 拒绝 (调用方回 402)。
 * @param {{good?:boolean, active?:boolean, reason?:string, plan?:string}} planActive
 */
function hardBlockReason(planActive) {
  if (licenseStateOf(planActive) !== "inactive") return null;
  const why =
    planActive.reason === "expired" ? "套餐已到期"
    : planActive.reason === "no_license" ? "尚未开通套餐"
    : "套餐未激活";
  return {
    reason: planActive.reason || "inactive",
    message: `${why}，AI 回复已停止，续费后自动恢复`,
  };
}

function shouldHardBlock(planActive) {
  return hardBlockReason(planActive) !== null;
}

module.exports = { licenseStateOf, hardBlockReason, shouldHardBlock };
