# Hermes Light Native

[English](README.md) | 한국어

[Hermes Agent](https://github.com/NousResearch/hermes-agent)는 내 서버에서 돌아가는 AI 에이전트입니다. Hermes Light Native는
그 에이전트와 PC에서 대화하는 작은 윈도우 프로그램입니다. Rust로 만들었고, 브라우저 엔진 없이
[GPUI](https://crates.io/crates/gpui)로 GPU에서 화면을 직접 그립니다. 에이전트는 서버에만 있고 PC에서는 창만 실행됩니다.

개인이 만든 비공식 프로젝트이며, Nous Research가 만들거나 지원하지 않습니다.

![Hermes Light Native의 대화 화면](docs/images/chat.png)

## 할 수 있는 일

- 대화 검색, 고정, 보관, 프로필 전환. 텔레그램이나 cron처럼 다른 경로로 한 대화도 읽을 수 있습니다.
- 추론 과정, 도구 실행, 표, 코드, 변경 내용을 포함한 답변을 실시간으로 표시
- 승인, 질문, 비밀번호 요청에 응답하고 윈도우 알림으로 받기
- 답변 중에 글을 보내 방향을 바꾸거나 다음 차례로 예약하기
- 파일과 그림을 선택하거나 끌어다 놓거나 붙여넣어 첨부
- 슬래시 명령, 모델과 추론 강도 선택, 실행 취소, 수정, 분기, 압축
- 에이전트의 플러그인을 켜고 끄기, 설정, 업데이트, 제거. 카탈로그나 git 주소에서 설치할 때는 플러그인이 갖는 권한을 먼저
  보여 줍니다.
- 비밀번호, 브라우저, 토큰 로그인. 서버 앞에 프록시가 있으면 헤더도 추가할 수 있습니다.
- 절전, 네트워크 변경, 서버 재시작 뒤에도 끊긴 지점부터 이어서 표시
- 데스크톱 앱의 테마를 라이트와 다크로 사용. 강조색을 바꾸거나 VS Code Marketplace의 색상 테마를 설치할 수도 있습니다.
- 한국어와 영어

PC에 Hermes를 설치하거나 실행하지 않으며 음성, 파일 탐색기, 예약 관리는 없습니다. 이런 기능은 공식 데스크톱 앱이나 웹
대시보드를 쓰면 됩니다.

## 설치

1. [최신 릴리스](https://github.com/boeingchoco/hermes-light-native/releases/latest)에서
   `Hermes-Light-Native-Setup-<버전>-x64.exe`를 받아 실행합니다. 관리자 권한은 필요 없습니다. 64비트 윈도우 10 1903
   이상이 필요합니다.
2. 코드 서명을 하지 않아서 처음 실행할 때 SmartScreen 경고가 나올 수 있습니다. *추가 정보*를 누른 뒤 *실행*을 고르면 됩니다.
   릴리스에 있는 `SHA256SUMS`로 받은 파일을 먼저 확인할 수 있습니다.
   `Get-FileHash .\Hermes-Light-Native-Setup-<버전>-x64.exe`
3. Hermes 서버 주소를 넣고 로그인합니다. 공식 데스크톱 앱에 저장한 연결은 가져올 수 있습니다.

서버에는 Hermes Agent v1.1.0 이상이 필요하고, PC에서 `hermes serve`나 대시보드에 접속할 수 있어야 합니다. PC와 서버
사이에는 HTTPS나 Tailscale 같은 사설 네트워크를 쓰세요.

자동 업데이트는 없습니다. 새 설치 파일을 그대로 덮어 설치하면 되고 설정은 유지됩니다.

| | |
|---|---|
| 프로그램 | `%LOCALAPPDATA%\Programs\HermesLightNative` |
| 설정, 저장된 연결, 로그 | `%APPDATA%\HermesLightNative` (`HERMES_LIGHT_DATA`로 바꿀 수 있음) |
| 로그인 토큰과 추가 헤더 | 윈도우 계정별로 DPAPI로 암호화 |

공식 데스크톱 앱과 따로 설치되며 서로 영향을 주지 않습니다.

## 데스크톱 플러그인 화면

플러그인(Ctrl+Shift+P)에서 카탈로그의 화면을 이 컴퓨터에 따로 설치할 수 있습니다.
공식 데스크톱 앱의 데이터 폴더(`%LOCALAPPDATA%\hermes` 또는 `HERMES_HOME`)에 있는
`desktop-plugins/<이름>/plugin.js`는 처음에 꺼져 있습니다.
코드가 바뀌면 다시 동의를 받습니다. 별도 프로세스로 실행하지만 운영체제 샌드박스는 없으므로
신뢰하는 플러그인만 켜세요. 각 화면의 설정은 설정 → 플러그인에 있습니다.

화면은 테마와 명령, 입력창 위아래의 버튼 등을 추가할 수 있습니다. 메시지를 보낼 때마다 확인을 받습니다.
답변의 카드를 열면 선택한 지시문과 세션 ID가 해당 플러그인에 전달됩니다.
간단한 SVG 도형과 내장 PNG, JPEG 이미지를 표시할 수 있습니다.

## 알려진 제한

- 코드 서명과 자동 업데이트가 없고 PAC 프록시 스크립트를 지원하지 않습니다.
- 테마는 색만 바꿉니다. 테마가 웹에서 불러오는 글꼴과 서버 스킨의 스타일시트는 적용하지 않습니다.
- 플러그인(Ctrl+Shift+P)에서 이 PC의 화면을 켤 수 있습니다. 데스크톱 SDK의 일부만 지원하며 오디오는 재생되지 않습니다. 플러그인 명령은 Ctrl+Shift+J로 엽니다.
- 알림은 앱을 켠 뒤 한 번이라도 연 채팅에서만 옵니다. 다른 채팅이 답을 기다리면 목록에 표시됩니다.
- 리눅스와 CI의 윈도우 서버에서 빌드하고 시험합니다. 한글 입력기, 알림, 배율이 서로 다른 모니터는
  [윈도우 확인 목록](docs/windows-checklist.md)에 따라 직접 확인합니다.

빌드와 개발 방법은 [README.md](README.md#build)와 [CONTRIBUTING.md](CONTRIBUTING.md)에 영어로 적혀 있습니다.

## 라이선스

[MIT](LICENSE). 아이콘과 화면 문구는 Hermes Agent(© Nous Research, MIT)에서 가져왔습니다. Pretendard, JetBrains Mono,
Oswald 글꼴은 SIL Open Font License를 따릅니다.
