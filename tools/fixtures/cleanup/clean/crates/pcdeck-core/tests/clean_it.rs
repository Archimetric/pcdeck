// 양성 대조군 — 허구 입력. 시험 코드이지만 지우거나 옮기지 않는다(시험 트리는 남겨 둔다).
#[cfg(test)]
mod helpers {
    pub fn make(p: &std::path::Path) {
        std::fs::create_dir_all(p).unwrap();
        std::fs::write(p.join("a.txt"), b"x").unwrap();
    }
}

#[test]
fn leaves_tree() {
    let dir = std::env::temp_dir().join("pcdeck-fixture-clean");
    helpers::make(&dir);
    assert!(dir.join("a.txt").exists());
}
