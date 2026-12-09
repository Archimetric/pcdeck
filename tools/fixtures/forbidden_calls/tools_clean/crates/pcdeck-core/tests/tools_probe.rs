// 허구 고정 입력(R12-T1b 양성 대조군) — 시험 폴더는 제품 소스가 아니다(금지 이름 목록을 글자로 들고 있는 시험).
const FORBIDDEN: [&str; 3] = ["ShellExecute", "WinVerifyTrust", ".Resolve("];
