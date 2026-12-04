# Peltor ComTac VI (v0.7)

**Active Hearing Defender for Windows**

실시간 **5ms 선행예측(Lookahead) 마스터링 브릭월 리미터**, **피크 엔벨로프 작은 소리 증폭(Upward Compression)**, **수류탄/섬광탄 이명(삐 소리) 자동 노치 억제**를 하나로 통합한 Windows용 데시벨 보호 유틸리티입니다.

발소리 같은 작은 소리는 거리감을 유지한 채 또렷하게 끌어올리고, 총성이나 수류탄 같은 갑작스러운 폭음은 **0.000 dB 오버슈트**로 차단하며, 피격 후 이어지는 고주파 이명(삐 소리)까지 실시간으로 추적해 `-42 dB` 억제합니다.

![Peltor ComTac VI v0.7 Preview](docs/preview.png)

## 주요 기능

- **5ms Lookahead + 2.5ms FIR 브릭월 리미터**
  - 큰 소리가 출력에 도달하기 5ms 전에 먼저 감지해 2.5ms 선형 램프로 부드럽게 감쇠합니다.
  - 디지털 하드 클리핑(파형 찌그러짐) 없이 `0.000 dB` 오버슈트로 폭음을 차단합니다.
- **수류탄/섬광탄 이명(삐 소리) 자동 노치 억제 (Adaptive Tinnitus Guard)**
  - `2.2 kHz ~ 15.0 kHz` 대역에서 주변 스펙트럼 대비 `+28 dB` 이상 돌출된 순음(예: 배틀그라운드 수류탄 `10.7 kHz -> 10.1 kHz` 이명)을 실시간 추적해 2단 바이쿼드 노치 필터로 최대 `-42 dB` 억제합니다.
  - 증폭 단계 앞단에서 동작하므로 이명 소리가 증폭되지 않으며, 발소리/음성 대역(`200 ~ 4000 Hz`)에는 `0.00 dB` 영향 없이 투명하게 통과합니다.
  - `출력 설정` 옆 V자 노치 아이콘으로 ON/OFF 할 수 있습니다.
- **피크 엔벨로프 작은 소리 증폭 (Pre-Lookahead Upward Compression)**
  - 그래프의 하늘색 `증폭` 선을 드래그해 `-58 dB ~ -42 dB` 구간의 작은 발소리까지 목표 레벨 근처로 자동 증폭합니다 (최대 `+18 dB`, 거리감 유지).
  - `-66 dB ~ -60 dB` 구간 부드러운 노이즈 게이트로 완전 무음 노이즈는 증폭하지 않으며, 30ms 수준의 짧은 발소리도 빠르게 감지해 끌어올립니다.
  - 증폭 단계가 5ms 룩어헤드 브릭월 앞단에서 동작해, 증폭 중 총성이 터져도 하드 클리핑이나 사운드 터짐 없이 상한선에서 정확히 차단합니다 (`-60.0 dB`로 내리면 `증폭 OFF`).
- **게임 렉 방지 및 초저부하 렌더링**
  - 자동 프로세스 후킹, 백그라운드 COM 세션 스캔, 안티치트 충돌 요소를 전부 배제하고 순수 Windows 볼륨믹서 수동 연결만 사용합니다.
  - 배경 그리드 캐싱 및 SIMD 코스메틱 곡선 렌더링으로 실시간 그래프가 켜진 상태에서도 메인 스레드 프레임 지연을 `~2.4 ms` 이하로 억제합니다.
  - 창이 비활성(게임 중)이어도 수동으로 끄기 전까지 실시간 그래프가 유지되며, 상단 파형 아이콘으로 그래프를 끄면 `0 FPS` 정지 및 `1 Hz` 유휴로 전환됩니다 (그래프 영역과 상한/증폭 선 드래그 조작은 유지).

## 사용 방법

1. 공식 디지털 서명 무료 가상 오디오 드라이버 **[VB-CABLE](https://vb-audio.com/Cable/)** 을 1회 설치합니다.
2. [Releases](https://github.com/M1NUT3M4N/peltor-comtac-vi/releases)에서 `Peltor_ComTac_VI_v0.7.exe`를 다운로드해 실행합니다.
3. 앱의 `출력 설정` 옆 **볼륨믹서 아이콘**을 눌러 Windows 볼륨믹서를 엽니다.
4. 소리를 제한할 게임(앱)의 출력 장치를 **`CABLE Input(VB-Audio Virtual Cable)`** 으로 지정합니다 (입력 장치는 기본값 유지).
5. 그래프에서 노란 선(`상한`)과 하늘 선(`증폭`)을 드래그하거나 마우스 휠로 원하는 dB에 맞춥니다.
6. 게임 중에는 상단 파형 아이콘으로 그래프를 꺼두면 렌더링 부하 없이 사용할 수 있습니다.
7. 앱 종료 시에는 볼륨믹서에서 해당 게임의 출력 장치를 다시 `기본값`으로 되돌려주세요.

> 설정 파일(`comtac_vi_settings.json`)은 실행 파일(`.exe`)과 같은 폴더에 포터블로 자동 저장됩니다.

## 소스 실행 및 EXE 빌드

### 요구 사항
- Windows 10 / 11 (64-bit)
- Python 3.12+
- VB-CABLE 드라이버

### 개발 환경 실행
```powershell
python -m venv .venv
.\.venv\Scripts\pip install -r requirements.txt
.\.venv\Scripts\python.exe peltor_comtac_vi.py
```

### 단일 포터블 EXE 빌드
```powershell
.\.venv\Scripts\pip install pyinstaller
.\build_exe.bat
```
빌드가 완료되면 `dist\Peltor_ComTac_VI_v0.7.exe`가 생성됩니다.

## 프로젝트 구조

```text
.
├── peltor_comtac_vi.py         # 앱 진입점 및 단일 인스턴스 뮤텍스
├── config.py                   # 포터블 JSON 설정 로드/저장
├── device_router.py            # Windows Core Audio 장치 감지 및 볼륨 조회
├── dsp_limiter.py              # 브릭월 + 피크 업워드 증폭 + 이명 노치 DSP 엔진
├── ui/
│   ├── main_window.py          # 메인 PySide6 윈도우
│   ├── graph_widget.py         # 초저부하 dB 오실로스코프 및 상한/증폭 드래그 위젯
│   ├── icons.py                # 벡터 SVG 아이콘 렌더러
│   └── styles.py               # QSS 다크 아키텍처 테마
├── assets/                     # 앱 아이콘 및 Pretendard 폰트
├── Peltor_ComTac_VI_v0.7.spec  # PyInstaller 단일 EXE 빌드 스펙
├── build_exe.bat               # EXE 빌드 스크립트
└── requirements.txt
```

## 크레딧

- UI 폰트: [Pretendard](https://github.com/orioncactus/pretendard) (SIL Open Font License 1.1)
- 가상 오디오 케이블: [VB-Audio VB-CABLE](https://vb-audio.com/Cable/)
