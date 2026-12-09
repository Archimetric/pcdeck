# Noise 공개 시험 벡터 — 출처·라이선스 (R5-T3, 원장 R-007)

`tests/peers_crypto_noise.rs` 가 `include_str!` 로 읽는다(시험이 파일을 만들지 않음). 배포본에는 들어가지 않는다(시험 전용).

두 파일은 원본 벡터 파일에서 **`Noise_XX_25519_AESGCM_SHA256`·`Noise_IK_25519_AESGCM_SHA256` 두 항목만** 원문 텍스트 조각 그대로
잘라 `{"vectors": [ … ]}` 로 감쌌다(값·키 순서·들여쓰기 그대로, 바깥 감싸기만 새로 씀). 뽑은 조각이 원본을 JSON 으로 읽은 같은
항목과 같은지 기계로 대조했다. 형식 = noise_wiki `Test-vectors`(메시지는 개시자부터 번갈아, 핸드셰이크와 전송 메시지 구분 없음).

| 파일 | 원본 | 원본 커밋(받은 날 HEAD) | 원본 파일 SHA-256 | 이 파일 SHA-256 | 라이선스 |
|---|---|---|---|---|---|
| `cacophony_xx_ik.json` | github.com/haskell-cryptography/cacophony `vectors/cacophony.txt`(944벡터) | `8ee9d41e34a1a596cfa3ab12aa4069ff87dc1247`(master) — 벡터 파일 마지막 변경 `18b7348c…`(2018-12-16) | `3bde7c09a6f349ee11c825c50fcc02649f8f02a47c857a459206b357f9386cae` | `fc65150d9fcea03b76137d11c30e5f1d6682d0d59afdd28f2f2c2a9356417efd` | **Unlicense**(퍼블릭 도메인 헌정 — 저장소 `LICENSE`, GitHub API spdx_id `Unlicense`) |
| `snow_xx_ik.json` | github.com/mcginty/snow `tests/vectors/snow.txt`(408벡터) | `8ac60f51cfe3e010c84f0a454cc575ad9204fa12`(main) — 벡터 파일 마지막 변경 `d00b360c…`(2025-03-04) | `69da433305fd045f6c9f01b656662a389d022688986fd39fbe7af009cd402fd3` | `410bee00e7ef843e8aa17500c2385a8524652bd0a768fe211895847fec8320f3` | **Apache-2.0 OR MIT**(`Cargo.toml` `license = "Apache-2.0 OR MIT"`, 저장소 `LICENSE-APACHE`·`LICENSE-MIT`) — 아래 MIT 고지를 택해 그대로 둔다 |

받은 날: 2026-11-17. 둘 다 반입을 허락하는 라이선스다(복제·수정·배포 허용 — MIT 는 아래 저작권·허가 고지를 함께 둘 것).

차이: cacophony 항목에는 `handshake_hash` 가 있다(핸드셰이크 해시 시점 대조에 씀). snow 항목에는 없고 `init_psks`·`resp_psks`(빈 목록)가 있다.

## cacophony — Unlicense 원문

```
This is free and unencumbered software released into the public domain.

Anyone is free to copy, modify, publish, use, compile, sell, or
distribute this software, either in source code form or as a compiled
binary, for any purpose, commercial or non-commercial, and by any
means.

In jurisdictions that recognize copyright laws, the author or authors
of this software dedicate any and all copyright interest in the
software to the public domain. We make this dedication for the benefit
of the public at large and to the detriment of our heirs and
successors. We intend this dedication to be an overt act of
relinquishment in perpetuity of all present and future rights to this
software under copyright law.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR ANY CLAIM, DAMAGES OR
OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE,
ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR
OTHER DEALINGS IN THE SOFTWARE.

For more information, please refer to <http://unlicense.org>
```

## snow — MIT 고지 원문(`snow_xx_ik.json` 에 적용)

```
MIT License

Copyright (c) 2021 Jake McGinty

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
