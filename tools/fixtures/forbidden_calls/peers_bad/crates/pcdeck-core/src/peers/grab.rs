// 허구 입력 — check_forbidden_calls.py 내 기기 규칙(G-6)의 음성 대조군. 줄마다 규칙 하나.
fn capture() { unsafe { BitBlt(dc, 0, 0, w, h, src, 0, 0, SRCCOPY) }; }
fn inject() { unsafe { SendInput(&inputs, size) }; }
fn spawn() { let _ = std::process::Command::new("cmd").spawn(); }
fn id() { GetVolumeInformationW(root, None, Some(&mut serial), None, None, None); }
fn reach() { crate::storage::fsops::volume::bus_type(path); }
fn reach_pcinfo() { let _ = crate::tools::pcinfo::collect(); }
