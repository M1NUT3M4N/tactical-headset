# Tactical Headset (v0.16)

**Active Hearing Defender for Windows**

실시간 **5ms 선행예측(Lookahead) 마스터링 브릭월 리미터**, **피크 엔벨로프 작은 소리 증폭(Upward Compression)**, **내장형 고주파 이명(삐 소리) 자동 노치 억제**, **수동 오디오 버퍼 스캔 및 출력 장치 직접 선택**을 하나로 통합한 Windows용 데시벨 보호 유틸리티입니다.

![Tactical Headset v0.16 Preview](docs/preview.png)

## 주요 기능

- **5ms Lookahead + 2.5ms FIR 브릭월 리미터**
  - 큰 소리가 출력에 도달하기 5ms 전에 먼저 감지해 2.5ms 선형 램프로 부드럽게 감쇠합니다.
  - 블록 축약 O(N) 선행예측 알고리즘으로 저사양 PC에서도 초저부하로 `0.000 dB` 오버슈트를 보장합니다.
- **내장형 고주파 이명(삐 소리) 자동 억제 (기본 내장)**
  - 별도 설정이나 토글 없이 보호 기능이 켜져 있을 때 `2.2 kHz ~ 15.0 kHz` 대역의 돌출 순음(`+28 dB` 이상)을 실시간 자동 추적해 C-SIMD 129-tap FIR 노치 필터로 최대 `-45 dB` 억제합니다.
  - 증폭 단계 앞단에서 동작하므로 이명 소리가 증폭되지 않으며, 음성 및 주변음 대역(`200 ~ 4000 Hz`)에는 영향 없이 투명하게 통과합니다.
- **피크 엔벨로프 작은 소리 증폭 (Pre-Lookahead Upward Compression)**
  - 그래프의 하늘색 `증폭` 선을 드래그해 `-58 dB ~ -42 dB` 구간의 작은 소리까지 목표 레벨 근처로 자동 증폭합니다 (최대 `+18 dB`, 거리감 유지).
  - `-66 dB ~ -60 dB` 구간 부드러운 노이즈 게이트로 완전 무음 노이즈는 증폭하지 않으며, 30ms 수준의 짧은 소리도 빠르게 감지해 끌어올립니다 (`-60.0 dB`로 내리면 `증폭 OFF`).
- **출력 장치 직접 선택 & Realtek USB Audio 호환성 강화**
  - 우측 상단 헤드셋 드롭다운에서 `자동 (기본 장치)` 또는 실제 스피커/헤드셋을 직접 선택할 수 있습니다.
  - Realtek USB Audio 등 동일 드라이버에 `스피커`와 `Digital Output(광출력)`이 공존하는 환경에서 광출력으로 잘못 연결되는 무음 현상을 방지하며, 96~384 kHz 고샘플레이트 및 VB-CABLE 음소거 상태도 자동 복구합니다.
- **수동 오디오 버퍼 스캔 & 저사양 PC 무끊김 최적화**
  - `세부 리미터 튜닝`의 **`오디오 버퍼 (Buffer)`** 트랙(기본값 `15 ms`, `15 ~ 100 ms` 수동 조절 지원)에서 `스캔` 버튼을 누르면 2.5초간 현재 PC의 실제 오디오 지터를 측정해 권장 수치를 표시하며, `적용` 버튼으로 즉시 반영할 수 있습니다 (상시 백그라운드 감시 없음).
  - **양방향 적응형 클럭 동기화 링버퍼**: 헤드셋 클럭이 VB-CABLE보다 빠르든 느리든 ±0.4% 범위의 비가청 미세 보간으로 버퍼 언더플로우(소리 끊김/깨짐)를 원천 차단합니다.
  - 자동 프로세스 후킹 및 COM 세션 스캔을 배제하고 순수 Windows 볼륨믹서 수동 연결만 사용합니다.
  - 배경 그리드 캐싱 및 SIMD 코스메틱 곡선 렌더링(15 FPS)으로 메인 스레드 부하를 극소화했으며, 상단 파형 아이콘으로 그래프를 수동으로 끄면 `0 FPS` 정지 및 `1 Hz` 유휴로 전환됩니다.

## 사용 방법

1. 공식 디지털 서명 무료 가상 오디오 드라이버 **[VB-CABLE](https://vb-audio.com/Cable/)** 을 1회 설치합니다 (64비트 Windows는 `VBCABLE_Setup_x64.exe`를 관리자 권한으로 실행 후 재부팅).
2. [Releases](https://github.com/M1NUT3M4N/tactical-headset/releases)에서 `Tactical_Headset_v0.16.exe`를 다운로드해 실행합니다.
3. 앱의 `출력 설정` 옆 **볼륨믹서 아이콘**을 눌러 Windows 볼륨믹서를 엽니다.
4. 소리를 제한할 앱의 출력 장치를 **`CABLE Input(VB-Audio Virtual Cable)`** 으로 지정합니다 (입력 장치는 기본값 유지).
5. 그래프에서 노란 선(`상한`)과 하늘 선(`증폭`)을 드래그하거나 마우스 휠로 원하는 dB에 맞춥니다.
6. 사용 중에는 상단 파형 아이콘으로 그래프를 꺼두면 렌더링 부하 없이 사용할 수 있습니다.
7. 앱 종료 시에는 볼륨믹서에서 해당 앱의 출력 장치를 다시 `기본값`으로 되돌려주세요.

> 설정 파일(`tactical_headset_settings.json`)은 실행 파일(`.exe`)과 같은 폴더에 포터블로 자동 저장됩니다.

## 소스 실행 및 EXE 빌드

### 요구 사항
- Windows 10 / 11 (64-bit)
- Python 3.12+
- VB-CABLE 드라이버

### 개발 환경 실행
```powershell
python -m venv .venv
.\.venv\Scripts\pip install -r requirements.txt
.\.venv\Scripts\python.exe tactical_headset.py
```

### 단일 포터블 EXE 빌드
```powershell
.\.venv\Scripts\pip install pyinstaller
.\build_exe.bat
```
빌드가 완료되면 `dist\Tactical_Headset_v0.16.exe`가 생성됩니다.

## 프로젝트 구조

```text
.
├── tactical_headset.py          # 앱 진입점 및 단일 인스턴스 뮤텍스
├── config.py                    # 포터블 JSON 설정 로드/저장
├── device_router.py             # Windows Core Audio 장치 감지 및 볼륨 조회
├── dsp_limiter.py               # 브릭월 + 피크 업워드 증폭 + C-SIMD FIR 이명 노치 + 적응형 링버퍼
├── ui/
│   ├── main_window.py           # 메인 PySide6 윈도우 (3트랙 튜닝 + 수동 버퍼 스캔)
│   ├── graph_widget.py          # 초저부하 15 FPS dB 오실로스코프 및 상한/증폭 드래그 위젯
│   ├── icons.py                 # 벡터 SVG 아이콘 렌더러
│   └── styles.py                # QSS 다크 아키텍처 테마
├── assets/                      # 앱 아이콘 및 Pretendard 폰트
├── Tactical_Headset_v0.16.spec  # PyInstaller 단일 EXE 빌드 스펙
├── build_exe.bat                # EXE 빌드 스크립트
└── requirements.txt
```

## 크레딧

- UI 폰트: [Pretendard](https://github.com/orioncactus/pretendard) (SIL Open Font License 1.1)
- 가상 오디오 케이블: [VB-Audio VB-CABLE](https://vb-audio.com/Cable/)
