# feri UI 설계

상태: 설계안 (구현 전). 이 문서는 문법과 동작을 정한다. 구현하면서 바뀐 점은 여기에 반영한다.

## 1. 게임에 필요한 UI 목록

공장 게임을 기준으로 추렸지만, 대부분의 PC 게임에 공통으로 필요하다.

| 분류 | UI | 필요한 위젯 / 기능 |
|---|---|---|
| 메뉴 | 메인 메뉴, 일시정지 메뉴 | 버튼, 세로 정렬, 가운데 앵커, 배경 패널 |
| 메뉴 | 설정 화면 (해상도, 전체화면, 볼륨, UI 배율, 키 설정) | 탭, 선택지 순환(`< 1920x1080 >`), 체크박스, 슬라이더, 키 입력 대기 버튼, 라벨+컨트롤 2열 정렬 |
| 메뉴 | 확인 대화상자 ("저장하지 않고 나갈까요?") | 모달(뒤 입력 차단, 배경 어둡게), 버튼 2개 |
| HUD | 핫바 (선택한 건물/아이템) | 이미지 슬롯, 선택 테두리, 개수 배지, 단축키 숫자 |
| HUD | 자원 표시, 시계, FPS | 아이콘+텍스트 가로 정렬, 모서리 앵커 |
| HUD | 알림 (토스트: "연구 완료!") | 일정 시간 후 사라지는 스택, 페이드 |
| 창 | 인벤토리, 창고 | 슬롯 격자, 드래그 앤 드롭, 툴팁, 우클릭 |
| 창 | 기계 정보 / 레시피 선택 | 제목 있는 창, 진행 바, 스크롤 목록, 목록 항목 선택 |
| 창 | 연구 트리 (나중에) | 스크롤/팬 가능한 큰 영역, 노드+선 |
| 월드 | 기계 위 이름표, 진행 바, 경고 아이콘 | 3D 위치를 화면 좌표로 투영해 붙이는 UI |
| 공통 | 툴팁 | 마우스 따라다니는 팝업, 화면 밖으로 안 나가게 |
| 공통 | 텍스트 입력 (세이브 이름) | 한 줄 입력, 커서, 붙여넣기는 나중에 |

여기서 위젯을 추리면 이렇다.

- **기본:** `text`, `image`, `button`, `image_button`
- **입력:** `checkbox`, `slider`, `choice`(순환 선택), `text_input`, `key_bind`
- **표시:** `progress`, `slot`(아이콘 + 개수 + 선택 상태)
- **배치:** `row`, `column`, `grid`, `stack`(겹치기), `spacer`, `scroll`
- **컨테이너:** `panel`(9-slice 배경), `window`(제목 + 닫기), `tabs`, `modal`, `tooltip`, `toast`
- **월드:** `world_anchor`

## 2. 레퍼런스 비교

| 방식 | 예 | 장점 | 단점 |
|---|---|---|---|
| 즉시 모드, 바로 배치 | Dear ImGui, Unity IMGUI | 코드가 짧고 상태 동기화가 없음 | 크기를 미리 알아야 해서 가운데 정렬이나 "내용에 맞춤"이 어려움 |
| 즉시 모드 + Response 객체 | egui | `if ui.button("x").clicked()`처럼 직관적, 위젯 상태는 ID로 내부 보관 | 레이아웃이 한 번에 흘러서 복잡한 정렬은 제약이 있음 |
| 즉시 모드 선언 + 레이아웃 패스 | Clay (C) | Flexbox 수준의 Fit/Grow/Fixed 크기와 정렬, 매 프레임 트리를 다시 만들어도 빠름 | 입력 판정을 하려면 이전 프레임 결과를 써야 함 |
| 유지 모드 | Qt, 웹 DOM, Godot Control | 에디터, 애니메이션, 스타일 시트 | 위젯 객체와 게임 상태 동기화, 콜백, 수명 관리 코드가 많음 |
| 선언형 조합 | SwiftUI, Flutter, React | 읽기 쉬운 트리 구조, 모디파이어 체인 | 런타임(diff, 상태 관리)이 무거움 |

**선택: egui의 문법 + Clay의 레이아웃.**

- 게임 코드는 매 프레임 `ui.button("시작").clicked()`처럼 쓴다(egui).
- 내부적으로는 그 프레임의 위젯 트리를 기록했다가, 다 쌓이면 레이아웃(Fit/Grow/Fixed, 정렬, 간격)을 계산하고 그린다(Clay).
- 클릭/호버 판정은 **이전 프레임에 계산된 사각형**으로 한다. 1프레임(16ms) 늦지만 체감할 수 없고, 덕분에 가운데 정렬, 내용 크기 맞춤, 오른쪽 정렬이 전부 자유롭다.
- 모디파이어 체인은 SwiftUI처럼 쓴다: `ui.button("시작").width(200).clicked()`. 트리를 나중에 레이아웃하니까 위젯을 만든 뒤에 크기를 바꿔도 된다.

AI가 짜기 좋은 이유: 위젯 하나가 코드 한 줄이고, 상태 동기화나 콜백 등록이 없고, 패턴이 egui와 같아서 이미 잘 알려진 형태다.

## 3. 좌표와 해상도

- 해상도는 실행 중에 바뀌지 않는다(CLAUDE.md 참고). 그래서 아래 값은 시작할 때 한 번 계산한다.
- UI는 기준 해상도 **1280×720 단위**로 작성한다. `scale = min(w/1280, h/720) * ui_scale`이다.
- 화면에 그릴 때 사각형은 정수 픽셀로 반올림한다.
- 마우스 좌표는 feri가 UI 단위로 바꿔서 준다.

## 4. 문법

크기·간격 인자는 `200`(정수)과 `200.0`(실수) 둘 다 받는다(`Px` 트레이트). 글자 크기는 `.size()`와 헷갈리지 않게 `.font_size()`다.

### 4.1 진입점

`Game`에 콜백 하나를 추가한다. 3D를 그린 다음에 호출된다.

```rust
impl Game for Factory {
    fn on_ui(&mut self, ui: &mut Ui) {
        self.hud(ui);
        if self.paused {
            self.pause_menu(ui);
        }
    }
}
```

- 화면 전환은 게임 상태로 분기한다(`match self.screen { ... }`). UI 쪽에 "화면 스택" 같은 개념은 두지 않는다.
- 게임 로직(`on_update`)은 `ctx.ui_wants_mouse()`를 보고 월드 클릭이나 카메라 회전을 막는다.

### 4.2 배치: 영역과 앵커

최상위 UI는 반드시 **영역(area)** 안에 둔다. 영역은 화면 어디에 붙을지를 정한다.

```rust
ui.area(Anchor::BottomCenter).offset(0, -16).show(|ui| { ... });
ui.area(Anchor::TopRight).offset(-12, 12).show(|ui| { ... });
ui.area(Anchor::Center).show(|ui| { ... });
```

`Anchor`는 `TopLeft, Top, TopRight, Left, Center, Right, BottomLeft, Bottom, BottomRight` 9개다. 영역 안의 기본 배치는 `column`이다.

### 4.3 레이아웃 컨테이너

```rust
ui.row(|ui| { ... });                         // 가로
ui.column(|ui| { ... });                      // 세로
ui.grid(10, |ui| { ... });                    // 10열 격자 (인벤토리)
ui.stack(|ui| { ... });                       // 겹쳐 쌓기 (아이콘 위에 배지)
ui.scroll(|ui| { ... }).height(300);          // 세로 스크롤
ui.spacer();                                  // 남는 공간 채우기 (Grow)
```

컨테이너 공통 모디파이어는 이렇다.

```rust
ui.row(|ui| { ... })
    .gap(8)                 // 자식 사이 간격
    .padding(12)            // 안쪽 여백 (padding_xy(16, 8) 도 있음)
    .align(Align::Center)   // 교차축 정렬: Start / Center / End / Stretch
    .justify(Justify::SpaceBetween); // 주축 분배: Start / Center / End / SpaceBetween
```

### 4.4 크기

모든 위젯과 컨테이너에 같은 규칙을 쓴다(Clay).

| 모디파이어 | 뜻 |
|---|---|
| (기본) | Fit: 내용에 맞춤 |
| `.width(200)` / `.height(48)` / `.size(200, 48)` | Fixed: 고정 크기 |
| `.grow()` / `.grow_x()` / `.grow_y()` | Grow: 부모의 남는 공간 차지 |
| `.min_width(120)` / `.max_width(400)` | 제한 |

### 4.5 위젯과 Response

위젯은 Response를 돌려준다. Response는 이전 프레임 결과로 판정한다.

```rust
let r = ui.button("시작");
r.clicked()        // 왼쪽 버튼을 눌렀다가 같은 위젯 위에서 뗌
r.right_clicked()
r.hovered()
r.pressed()        // 눌려 있는 중
r.dragged()        // 드래그 중
r.drag_delta()     // 이번 프레임 드래그 이동량
r.rect()           // 이전 프레임의 화면 사각형 (UI 단위)
```

위젯 목록은 이렇다.

```rust
ui.text("점수: 120");                         // impl Into<Cow<str>>, format!도 가능
ui.text(format!("철판 {}", n)).font_size(24).color(Color::YELLOW);
ui.image(tex).size(32, 32);
ui.button("시작");
ui.image_button(tex).size(48, 48);
ui.checkbox(&mut self.settings.fullscreen, "전체화면");
ui.slider(&mut self.settings.volume, 0.0..=1.0);
ui.choice(&mut self.settings.resolution, &RESOLUTIONS);   // < 1920x1080 > , 인덱스 수정
ui.progress(machine.progress);                            // 0..1
ui.slot(Some(item.icon)).count(item.count).selected(i == self.hotbar_sel);   // 아이콘 없으면 None
ui.text_input(&mut self.save_name).width(240);
ui.key_bind(&mut self.settings.keys.jump);                // 클릭 후 다음 키 입력으로 설정
```

- **데이터 바인딩:** 값은 `&mut`로 넘기고 위젯이 직접 고친다(egui). 값이 바뀐 프레임에는 `.changed()`가 true다. 텍스트는 박스가 더 크면 세로 가운데 정렬된다.
- **내부 상태:** 슬라이더 드래그 중, 스크롤 위치, 텍스트 커서 같은 것은 feri가 위젯 ID로 보관한다. 게임은 신경 쓰지 않는다.

### 4.6 위젯 ID: 자동

- ID를 직접 적지 않는다. `#[track_caller]`로 얻은 호출 위치 + 부모 ID + 같은 부모 안에서 그 호출 위치가 몇 번째인지를 해시해서 만든다.
- 루프 안의 버튼도 순서대로 구분된다.
- 목록 순서가 바뀌는 경우(정렬되는 인벤토리 등)에만 `ui.key(item.id, |ui| ...)`로 고정 키를 준다.

### 4.7 컨테이너 위젯

```rust
ui.panel(|ui| { ... });                                   // 테마의 9-slice 배경
ui.window("창고", &mut self.storage_open, |ui| { ... });  // 제목 + 닫기 버튼, false가 되면 닫힘
ui.tabs(&mut self.settings_tab, &["화면", "소리", "조작"]); // 탭 바, 인덱스 수정
ui.modal(|ui| { ... });            // 화면 전체 어둡게, 아래 레이어 입력 차단, 가운데 배치
ui.button("판매").tooltip(|ui| { ui.text("철판 10개를 판매합니다"); });
ui.toast("연구 완료!");            // 어디서든 호출, 오른쪽 아래에 쌓였다가 3초 후 사라짐
```

### 4.8 드래그 앤 드롭

```rust
let r = ui.slot(item.icon).count(item.count);
r.drag_source(SlotRef { inv: Inv::Player, index: i });    // 드래그 시작 시 payload 등록
if let Some(from) = r.dropped::<SlotRef>() {              // 이 위젯 위에 놓였을 때
    self.inventory.move_item(from, SlotRef { inv: Inv::Player, index: i });
}
```

드래그 중에는 payload의 아이콘이 마우스를 따라다닌다(`drag_source`에 넘긴 위젯 모양을 그대로 그림).

### 4.9 월드 앵커

```rust
for m in &self.machines {
    ui.world_anchor(m.pos + vec3(0.0, 1.5, 0.0)).show(|ui| {
        ui.progress(m.progress).width(40);
    });
}
```

카메라로 투영해서 화면 위치를 구한다. 카메라 뒤나 화면 밖이면 그리지 않는다.

### 4.10 레이어

그리는 순서와 입력 우선순위는 레이어로 고정한다.

`World(월드 앵커) < Hud(영역) < Window < Modal < Popup(툴팁, 드롭다운) < Toast < Drag`

위 레이어의 위젯이 마우스를 먼저 가져간다. 모달이 열려 있으면 그 아래 레이어는 입력을 받지 않는다.

### 4.11 스타일과 테마

- `Theme`는 시작할 때 한 번 설정한다. 폰트, 색, 위젯 상태별 9-slice 텍스처(normal/hover/pressed/disabled)를 담는다.
- 테마가 없으면 단색 사각형으로 그리는 기본 테마를 쓴다.

```rust
ui.set_theme(Theme {
    font: ctx.load_font("assets/ui/font.png", "assets/ui/font.txt")?,
    button: NineSlice::new(ctx.load_texture("assets/ui/button.png")?, 8),
    ..Theme::default()
});
```

- 위젯별로 바꿀 때는 모디파이어를 쓴다: `.color()`, `.bg(nine_slice)`, `.text_color()`, `.enabled(false)`.

### 4.12 텍스트

- **TTF를 feri가 직접 읽는다** (`src/font.rs`: TrueType `glyf` 파서 + 커버리지 누적 래스터라이저, `src/text.rs`: 화면에 나온 글자만 굽는 1024x1024 글리프 아틀라스). 한글도 같은 경로로 된다.
- 가변 폰트 지원: `ctx.load_font_with("NotoSansKR.ttf", &[("wght", 450.0)])`처럼 굵기를 고른다(구글 폰트 VF는 기본값이 Thin인 경우가 많음).
- 지원 안 함: CFF(.otf), 커닝, 힌팅, 자동 줄바꿈(`\n`만).
- 글자는 실제 픽셀 크기(`font_size * scale`)로 래스터라이즈해서 선명하다.

## 5. 예시

### 핫바 (HUD)

```rust
fn hud(&mut self, ui: &mut Ui) {
    ui.area(Anchor::Bottom).offset(0, -16).show(|ui| {
        ui.panel(|ui| {
            ui.row(|ui| {
                for (i, slot) in self.hotbar.iter().enumerate() {
                    if ui.slot(slot.icon).count(slot.count).selected(i == self.selected).clicked() {
                        self.selected = i;
                    }
                }
            }).gap(4);
        }).padding(6);
    });

    ui.area(Anchor::TopRight).offset(-12, 12).show(|ui| {
        ui.text(format!("FPS {:.0}", self.fps)).font_size(14);
    });
}
```

### 일시정지 메뉴

```rust
fn pause_menu(&mut self, ui: &mut Ui) {
    ui.modal(|ui| {
        ui.panel(|ui| {
            ui.column(|ui| {
                ui.text("일시정지").font_size(32);
                if ui.button("계속하기").grow_x().clicked() { self.paused = false; }
                if ui.button("설정").grow_x().clicked() { self.screen = Screen::Settings; }
                if ui.button("나가기").grow_x().clicked() { self.confirm_quit = true; }
            }).gap(8).align(Align::Stretch).width(240);
        }).padding(24);
    });
}
```

### 설정 화면 (해상도는 재시작 후 적용)

```rust
ui.area(Anchor::Center).show(|ui| {
    ui.window("설정", &mut self.settings_open, |ui| {
        ui.tabs(&mut self.tab, &["화면", "소리"]);
        match self.tab {
            0 => {
                ui.grid(2, |ui| {
                    ui.text("해상도");     ui.choice(&mut self.draft.resolution, &RESOLUTIONS);
                    ui.text("전체화면");   ui.checkbox(&mut self.draft.fullscreen, "");
                    ui.text("UI 배율");    ui.choice(&mut self.draft.ui_scale, &["100%", "125%", "150%"]);
                }).gap(10);
                if self.draft.resolution != self.settings.resolution {
                    ui.text("해상도는 재시작 후 적용됩니다").color(Color::GRAY);
                }
            }
            _ => { ui.slider(&mut self.draft.volume, 0.0..=1.0); }
        }
        ui.row(|ui| {
            ui.spacer();
            if ui.button("적용").clicked() { self.settings = self.draft.clone(); self.settings.save(); }
        });
    }).width(480);
});
```

## 6. 구현 순서

1. **(완료) 2D 렌더 패스:** 3D 다음에 알파 블렌딩, 깊이 없음. 정점 버퍼 하나에 사각형을 모으고 텍스처가 바뀔 때만 draw를 나눈다. `load_texture`.
2. **(완료) Ui 코어:** 노드 트리 기록, 자동 ID, 레이아웃 패스(Fit/Grow/Fixed, gap, padding, align, justify), 앵커 영역, 이전 프레임 사각형으로 Response 판정, `wants_mouse`.
3. **(완료) 기본 위젯:** `text`(TTF), `image`, `button`, `image_button`, `panel`, `spacer`, `stack`, 9-slice 스킨(`Theme::button_image`/`panel_image`, `.bg_image()`).
4. **(완료) 입력 위젯:** `checkbox`, `slider`, `choice`, `progress`, `slot`.
5. **레이어:** `modal`, `tooltip`, `toast`, `window`, `tabs`.
6. **나머지:** `scroll`, `grid`, 드래그 앤 드롭, `world_anchor`, `text_input`, `key_bind`.

각 단계가 끝날 때마다 factory에 실제 화면을 붙여서 확인한다(1~3: 메인 메뉴, 4: 설정, 5: 일시정지/확인창, 6: 인벤토리).
