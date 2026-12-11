# Tactical Headset (v0.19)

**Active Hearing Defender for Windows (Zero-GPU Pure Rust Native)**

실시간 **5ms 선행예측(Lookahead) 마스터링 브릭월 리미터**, **피크 엔벨로프 작은 소리 증폭(Upward Compression)**, **내장형 고주파 이명(삐 소리) 자동 노치 억제**, **수동 오디오 버퍼 스캔 및 출력 장치 직접 선택**을 **GPU 3D 컨텍스트 없는 순수 Rust 네이티브(Direct WASAPI + 순수 CPU 2D Win32 GDI)**로 구현한 Windows용 초저부하 데시벨 보호 유틸리티입니다.

![Tactical Headset v0.19 Preview](docs/preview.png)

## 주요 기능

- **Zero-GPU 100% 순수 Rust 네이티브 (배그·게임 렉 및 DWM/드라이버 간섭 제로)**
  - OpenGL·Direct3D·Vulkan 등 **GPU 3D 드라이버를 전혀 로드하지 않는** 순수 CPU 2D 소프트웨어 렌더러(Win32 GDI)를 사용해 AMD Adrenalin(`amdihk64.dll`/`atio6axx.dll`) 및 NVIDIA OpenGL 3D 게임 후킹·WDDM 컨텍스트 전환·DWM DirectFlip 해제를 원천 차단했습니다.
  - 그래프 OFF 또는 창 최소화 시 UI 스레드가 OS 대기(`0 FPS`)로 완전 잠들어 GPU/DWM 부하 `0%`를 유지합니다.
  - Windows **Direct WASAPI 이벤트 구동(Shared Mode)** + **완전 Lock-Free SPSC 오디오 파이프(`ringbuf`)** + **무할당 원자적 DSP 파라미터**로 오디오 콜백 내 뮤텍스 대기 및 힙 할당 `0회`를 달성했습니다.
  - 마지막으로 조절한 창 크기를 `tactical_headset_settings.json`에 자동 저장해 재실행 시 그대로 복원합니다.
  - 실행 시 임시 압축 해제 없이 즉시 기동되는 단일 포터블 `.exe` (`Pretendard` 한글 폰트 내장).
- **5ms Lookahead + 2.5ms FIR 브릭월 리미터**
  - 큰 소리가 출력에 도달하기 5ms 전에 먼저 감지해 2.5ms 선형 램프로 부드럽게 감쇠합니다 (`0.000 dB` 오버슈트 보장).
- **내장형 고주파 이명(삐 소리) 자동 억제 (기본 내장)**
  - 별도 설정이나 토글 없이 보호 기능이 켜져 있을 때 `2.2 kHz ~ 15.0 kHz` 대역의 돌출 순음(`+28 dB` 이상)을 `rustfft`로 자동 추적해 129-tap FIR 노치 필터로 최대 `-45 dB` 억제합니다.
  - 증폭 단계 앞단에서 동작하므로 이명 소리가 증폭되지 않으며, 음성 및 주변음 대역(`200 ~ 4000 Hz`)에는 영향 없이 통과합니다.
- **피크 엔벨로프 작은 소리 증폭 (Pre-Lookahead Upward Compression)**
  - 그래프의 하늘색 `증폭` 선을 드래그해 `-58 dB ~ -42 dB` 구간의 작은 소리까지 목표 레벨 근처로 자동 증폭합니다 (최대 `+18 dB`, `-66 ~ -60 dB` 노이즈 게이트, `-60.0 dB`로 내리면 `증폭 OFF`).
- **출력 장치 직접 선택 & Realtek USB Audio 완벽 호환**
  - Windows Core Audio **Endpoint ID**로 직접 WASAPI 스트림을 열어 Realtek USB Audio 등에서 광출력(`Realtek Digital Output`)으로 오매칭되는 무음 현상을 원천 차단했습니다.
  - 우측 상단 헤드셋 드롭다운에서 `자동 (기본 장치)` 또는 실제 스피커/헤드셋을 직접 선택할 수 있으며, 96~384 kHz 고샘플레이트 및 VB-CABLE 음소거 상태도 자동 복구합니다.
- **수동 오디오 버퍼 스캔 (기본값 `15 ms`, `15 ~ 100 ms`)**
  - `세부 리미터 튜닝 > 오디오 버퍼`에서 `스캔` 버튼을 누르면 2.5초간 실제 오디오 콜백 지터를 측정해 권장 수치를 표시하며, `적용` 버튼으로 즉시 반영할 수 있습니다.
  - **임계 감쇠 중간값 PI 클럭 동기화 링버퍼**: 양방향 ±0.40% 비가청 미세 보간으로 `15 ms` 저지연에서도 언더플로우/오버플로우를 방지합니다.

## 사용 방법

1. 공식 디지털 서명 무료 가상 오디오 드라이버 **[VB-CABLE](https://vb-audio.com/Cable/)** 을 1회 설치합니다 (64비트 Windows는 `VBCABLE_Setup_x64.exe`를 관리자 권한으로 실행 후 재부팅).
2. [Releases](https://github.com/M1NUT3M4N/tactical-headset/releases)에서 `Tactical_Headset_v0.19.exe`를 다운로드해 실행합니다.
3. 앱의 `출력 설정` 옆 **볼륨믹서 아이콘**을 눌러 Windows 볼륨믹서를 엽니다.
4. 소리를 제한할 앱의 출력 장치를 **`CABLE Input(VB-Audio Virtual Cable)`** 으로 지정합니다 (입력 장치는 기본값 유지).
5. 그래프에서 노란 선(`상한`)과 하늘 선(`증폭`)을 드래그하거나 마우스 휠로 원하는 dB에 맞춥니다.
6. 게임 중에는 상단 파형 아이콘으로 그래프를 꺼두면 UI 부하 없이 사용할 수 있습니다.
7. 앱 종료 시에는 볼륨믹서에서 해당 앱의 출력 장치를 다시 `기본값`으로 되돌려주세요.

> 설정 파일(`tactical_headset_settings.json`)은 실행 파일(`.exe`)과 같은 폴더에 포터블로 자동 저장됩니다.

## 소스 빌드 (Rust)

### 요구 사항
- Windows 10 / 11 (64-bit)
- Rust stable (`x86_64-pc-windows-gnu` 또는 `x86_64-pc-windows-msvc`)
- VB-CABLE 드라이버

### 단일 포터블 EXE 빌드
```powershell
cargo test
.\build_exe.bat
```
빌드가 완료되면 `dist\Tactical_Headset_v0.19.exe`가 생성됩니다.

## 프로젝트 구조

```text
.
├── Cargo.toml                  # Rust 프로젝트 및 의존성 설정
├── build.rs                    # Windows EXE 아이콘 리소스 임베드
├── src/
│   ├── main.rs                 # 앱 진입점 및 단일 인스턴스 뮤텍스
│   ├── config.rs               # 포터블 JSON 설정 로드/저장
│   ├── audio_device.rs         # Windows Core Audio Endpoint ID 탐지 및 볼륨 조회
│   ├── dsp.rs                  # 129-tap FIR 이명 노치 + 업워드 증폭 + 5ms 브릭월 + PI 링버퍼
│   ├── engine.rs               # 이벤트 구동 Direct WASAPI 오디오 엔진 (Zero MMCSS throttling)
│   ├── sw_render.rs            # Zero-GPU 순수 CPU 2D egui 래스터라이저 (Win32 GDI)
│   └── ui.rs                   # Pretendard 내장 다크 아키텍처 UI 및 드래그 오실로스코프
├── assets/                     # 앱 아이콘(.ico/.png/.rc) 및 Pretendard 폰트
└── build_exe.bat               # Rust Release EXE 빌드 스크립트
```

## 크레딧

- UI 폰트: [Pretendard](https://github.com/orioncactus/pretendard) (SIL Open Font License 1.1)
- 가상 오디오 케이블: [VB-Audio VB-CABLE](https://vb-audio.com/Cable/)
