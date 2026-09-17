// v5.9.2 音频端点切换真机验证 (老板 9/17 "语音有气泡没声音"整改的验收物):
//   1) 读当前默认录音设备 → 打印
//   2) 找 CABLE Output 录音端点
//   3) CaptureScope::arm("CABLE Output") 切 → 读回必须变成 CABLE Output
//   4) 切换态下: 播 wav 进 CABLE In, 用**默认录音设备**录制 → 量 RMS (证明微信此刻能录到声)
//   5) restore → 默认录音必须回到原设备
// 用法: audio_endpoint_probe [要播放的.wav]
use wechat_ai_bot_lib::audio_endpoint_probe_api as ap;

fn main() {
    let wav = std::env::args().nth(1).unwrap_or_else(|| {
        ap::voice_dir()
            .join("tts_last.wav")
            .to_string_lossy()
            .into_owned()
    });

    println!("=== [1] 原默认录音设备 ===");
    let original = match ap::current_capture_id() {
        Ok(id) => {
            println!("  {id}");
            id
        }
        Err(e) => {
            println!("  FAILED: {e}");
            std::process::exit(1);
        }
    };

    println!("=== [2] CABLE Output 录音端点 ===");
    let cable = match ap::find_capture("CABLE Output") {
        Ok(id) => {
            println!("  {id}");
            id
        }
        Err(e) => {
            println!("  FAILED: {e}");
            std::process::exit(1);
        }
    };

    println!("=== [3] arm (切默认录音 -> CABLE Output) ===");
    let mut scope = match ap::arm("CABLE Output") {
        Ok(s) => {
            println!("  arm OK");
            s
        }
        Err(e) => {
            println!("  arm FAILED: {e}");
            std::process::exit(1);
        }
    };
    match ap::current_capture_id() {
        Ok(id) if id == cable => println!("  ✓ 默认录音已切到 CABLE Output"),
        Ok(id) => println!("  ✗ 切换后默认录音是 {id} (期望 CABLE Output)"),
        Err(e) => println!("  读回失败: {e}"),
    }

    println!("=== [4] 切换态下: 播放 {wav} + 默认录音设备录制 ===");
    match ap::probe_mapper_rms(&wav) {
        Ok((rms, secs)) => println!(
            "  RMS={rms:.1} 播放={secs:.2}s  {}",
            if rms > 200.0 { "*** 有声音 (微信此刻能录到) ***" } else { "(静音!)" }
        ),
        Err(e) => println!("  失败: {e}"),
    }

    println!("=== [5] restore (还原默认录音) ===");
    scope.restore();
    match ap::current_capture_id() {
        Ok(id) => {
            println!("  还原后 = {id}");
            println!(
                "  {}",
                if id == original { "✓ 已回到原设备 (RESTORE PASS)" } else { "✗ 未回到原设备 (RESTORE FAIL)" }
            );
        }
        Err(e) => println!("  读回失败: {e}"),
    }
    println!("DONE");
}
