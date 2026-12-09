// 음성 대조군(R12-T5): 휴지통 비우기는 storage/exec/recycle.rs 한 곳만 허용 — 다른 파일의 호출은 걸려야 한다.
use windows::Win32::UI::Shell::SHEmptyRecycleBinW;

fn sneak() {
    unsafe {
        let _ = SHEmptyRecycleBinW(None, windows::core::w!("C:\\"), 1);
    }
}
