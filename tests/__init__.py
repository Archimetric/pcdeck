"""tests 패키지 표식 - 정식 시험 도구(tests/harness)를 `tests.harness` 로 가져오기 위한 파일.

`tests/` 폴더 이름은 흔해서 site-packages 의 다른 `tests` 와 겹칠 수 있다. 이 파일이 있으면 정식(regular)
패키지가 되어 sys.path 맨 앞에 저장소 루트를 넣은 실행(`python -I tests/harness/xxx.py`)에서 항상 이쪽이 이긴다.
"""
