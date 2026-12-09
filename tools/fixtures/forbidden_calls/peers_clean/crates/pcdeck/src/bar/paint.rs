// 허구 입력 — 내 기기 밖(막대 그리기)의 BitBlt 는 이 규칙의 대상이 아니다(경로 대조군).
fn paint() { unsafe { BitBlt(dc, 0, 0, w, h, mem, 0, 0, SRCCOPY) }; }
