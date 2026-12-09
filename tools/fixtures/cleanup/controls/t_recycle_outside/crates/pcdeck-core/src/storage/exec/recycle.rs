// 음성 대조군(R12-T5): 허용 위치라도 2건(가져오기 1 + 호출 1)을 넘으면 걸려야 한다 — 여기는 3건.
use windows::Win32::UI::Shell::SHEmptyRecycleBinW;

fn one(w: windows::core::PCWSTR) {
    unsafe {
        let _ = SHEmptyRecycleBinW(None, w, 7);
        let _ = SHEmptyRecycleBinW(None, windows::core::PCWSTR::null(), 7);
    }
}
