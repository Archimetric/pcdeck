// 허구 고정 입력(R12-T8 음성 대조군) — 정적 보호 판정 자리
fn owner(name: &str) {
    let ok = unsafe { LookupAccountNameW(None, name, sid, &mut n, dom, &mut d, &mut use_) };
}
