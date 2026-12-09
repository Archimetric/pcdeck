// 대조군 ⓕ — 허구 입력. 시험 코드(tests/)도 지우지 않는다 — 시험 트리 정리용 remove_dir_all 도 안 된다.
#[test]
fn tidy_tree() {
    let dir = std::env::temp_dir().join("pcdeck-fixture-tree");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
}
