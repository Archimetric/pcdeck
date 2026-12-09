// 허구 입력 — 내 기기 밖이어도 허용 파일이 아니면 하드웨어 식별 조회는 실패(AC-37).
fn board() { q("SELECT SerialNumber FROM Win32_BaseBoard"); }
