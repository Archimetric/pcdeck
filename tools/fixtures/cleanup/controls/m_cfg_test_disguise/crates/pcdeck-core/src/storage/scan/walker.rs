// 보강 대조군 — 허구 입력. 제품 src 파일에 #[cfg(test)] 를 붙여 지우기를 숨긴다. 시험 코드에는 면제가 없다.
pub fn walk() {}

#[cfg(test)]
mod helpers {
    pub fn wipe(p: &std::path::Path) {
        let _ = std::fs::remove_dir_all(p);
    }
}

#[cfg(test)]
#[allow(dead_code)]
fn wipe_one(p: &std::path::Path) {
    let _ = std::fs::remove_file(p);
}
