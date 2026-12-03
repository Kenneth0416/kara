# Kara：家用 KTV（M1 骨架）

一台 Mac（之後也支援 Windows）同時做三件事：

- **點歌台**（Mac 螢幕）：首頁大卡片（推薦、歌手、全部歌曲、最近唱過、收藏、掃碼點歌）進到二級頁面，右邊是已點歌曲，底部固定播放列。整個畫面一頁放得下，歌多時用翻頁，不會捲動。
- **電視**（HDMI 外接螢幕）：自動全螢幕。有 MV 就靜音播 MV 並跟著伴奏對時，沒有就放動態背景；下方是大字逐字歌詞和下一句，前奏有倒數，開頭顯示歌名，最後 10 秒預告下一首。沒有任何按鈕。
- **手機點歌**：手機和 Mac 連同一個 Wi-Fi，掃控制台上的 QR Code 就能點歌、插播、排序、切歌、暫停、調伴奏音量。控制台和所有手機同時可用、即時同步。

技術：Tauri 2（網頁 UI）+ C++17 音訊引擎（RtAudio，Mac 用 Core Audio，48 kHz / 128 frames）+ Rust 內建區網伺服器（axum + WebSocket）。

## 在 Mac 上跑起來

需要先裝（只要裝一次）：

```bash
xcode-select --install                                         # Xcode 命令列工具
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh # Rust
brew install node                                              # Node.js 18 以上
```

然後：

```bash
git clone https://github.com/Kenneth0416/kara.git
cd kara
npm install
npm run tauri dev
```

第一次編譯大約 3 到 5 分鐘，之後幾秒。

- macOS 會問「終端機要使用麥克風」：請允許（電平表和延遲測試需要）。
- macOS 會問「是否允許接受連入連線」：請允許，否則手機連不上。
- 沒接 URX22C 也能跑：控制台顯示「無聲模式」，歌詞和手機點歌照常運作，方便先試介面。

## M1 測試清單

1. **音訊**：「音訊裝置」選 URX22C、緩衝 128，按「開啟」。上方應顯示「48 kHz · 128（2.7 ms）」。
2. **伴奏**：點「夜車」，喇叭應該出聲。底部進度條會走。
3. **麥克風**：對 3310UH 講話，MIC 1 / MIC 2 電平會動。
4. **延遲**：把一支麥克風靠近 MR5BT，按「量測延遲」，記下「來回延遲 xx ms」。
5. **電視**：接上 HDMI（延伸桌面，不要鏡像）。2 秒內電視自動全螢幕，看到背景和逐字歌詞。拔掉再插回也應自動回來。沒接電視時勾「沒接電視時用視窗預覽」可在 Mac 上看電視畫面。
6. **手機點歌**：手機連同一個 Wi-Fi，掃控制台的 QR Code。用兩支手機和控制台同時點歌、插播、調順序、切歌，三邊應該一兩百毫秒內同步。
7. **自己的歌**：按「聲音設定」，在「歌庫」填資料夾路徑（預設 `~/Music/Kara`），按「掃描」。格式見下面「歌庫格式」。

請把結果回報給我，並附上狀態檔 `session.json`（路徑寫在「聲音設定」最下面；Mac 上通常是 `~/Library/Application Support/app.kara.ktv/session.json`）：

```
裝置名稱顯示：
開啟結果（成功 / 錯誤訊息）：
緩衝 128 時 xrun 數：
來回延遲：____ ms（緩衝 64：____ ms）
電視自動全螢幕：可以 / 不行（說明）
手機連線：可以 / 不行（手機型號）
```

## 歌庫格式

兩種都可以放在同一個資料夾，子資料夾也會掃到（最多四層）：

1. **UltraStar 歌包**（優先）：每首一個資料夾，裡面一個 `.txt` 歌譜。會讀 `#TITLE`、`#ARTIST`、`#MP3` 或 `#AUDIO`、`#INSTRUMENTAL`（伴奏，有的話優先播它）、`#VIDEO`、`#VIDEOGAP`、`#COVER`、`#BPM`、`#GAP`，以及音符行（含音高，之後做評分用）。現成的 UltraStar 歌庫可以直接用。
2. **一般音訊檔**：WAV、MP3、M4A、FLAC、OGG。旁邊放同名 `.lrc` 就有歌詞（支援逐字 `<mm:ss.xx>`）、同名 `.jpg/.png` 當封面、同名 `.mp4` 當 MV。檔名可用「歌手 - 歌名」。檔名有「伴奏」「Instrumental」會標成伴奏。

MV 建議用 H.264 的 MP4。電視放不了的影片會自動改用動態背景。

## 介面風格

點歌台右上角的「風格」可以換 9 種介面，點歌台、電視和所有手機會一起換，選擇會記在 `kara-user.json`：

輕唱（預設）、霓虹招牌、包浩斯、新粗野主義、水墨宣紙、卡帶音響、城市流行、孔版印刷、空間玻璃。

- 字型從 Google Fonts 載入；沒有網路時會改用系統字型（Mac：蘋方、宋體、楷體；Windows：微軟正黑體、新細明體、標楷體），版面不變。
- 「空間玻璃」的背景顏色跟著正在唱的歌變。它的玻璃模糊最吃顯示卡，舊電腦可以在風格面板勾「關閉玻璃模糊」。
- 新增風格：在 `src/shared/theme.ts`、`src-tauri/src/core.rs` 的 `THEMES` 和 `phone.html` 加上同一個 id，再到 `src/console/themes.css`、`src/tv/themes.css`、`phone.html` 各寫一段樣式。

## 手機連不上時

- 確認手機不是用行動網路，也不是連「訪客 Wi-Fi」（很多路由器會隔離訪客裝置）。
- 「系統設定 → 網路 → 防火牆」若開著，允許 Kara（或開發時的終端機）接受連入連線。
- 控制台顯示的網址（例如 `http://192.168.1.23:8765/?k=xxxxxx`）可以直接在手機瀏覽器輸入。
- `?k=` 是房間代碼，每次啟動 App 都會換一個，沒有代碼的人不能點歌。

## 專案結構

```
src-tauri/
  engine/            C++ 音訊引擎（engine.cpp、dsp_slot.h 是之後音效演算法的插槽介面）
  src/engine.rs      Rust ↔ C++ 橋接（cxx）
  src/core.rs        點歌佇列、播放時鐘、收藏、最近唱過（控制台和手機共用）
  src/library.rs     歌庫掃描、UltraStar 歌譜解析
  src/media.rs       音訊解碼（symphonia：MP3、M4A、FLAC、WAV、OGG）
  src/server.rs      手機點歌伺服器（HTTP + WebSocket + QR Code）
  src/phone.html     手機點歌頁（內嵌進 App）
  src/lib.rs         Tauri 指令、電視視窗自動偵測與全螢幕
src/
  console/           控制台（themes.css：各風格樣式）
  tv/                電視畫面（themes.css：各風格的歌詞和背景）
  shared/lrc.ts      LRC 歌詞解析（含逐字）
  shared/theme.ts    風格清單、字型載入、套用風格
```

測試：`npm test`（歌詞解析）、`cd src-tauri && cargo test --lib`（點歌佇列）。

除錯用環境變數：`KARA_MUSIC_DIR`（歌曲資料夾）、`KARA_TV_PREVIEW=1`（啟動就開電視預覽）、`KARA_ROOM_KEY`（固定房間代碼）。

## 目前還沒做（之後的里程碑）

- AI 去人聲（HTDemucs，參數先用 `--two-stems vocals --shifts 0 --segment 7`）、升降 Key（signalsmith-stretch）。
- 娛樂評分：引擎上做即時音高偵測，對照 UltraStar 音高（沒有歌譜時用去人聲後的人聲音軌抽旋律）。分數只在電視上短暫顯示。
- 音訊介面熱插拔（拔掉 URX22C 後自動等它回來）。
- Windows 版用 ASIO（目前 Windows 編譯走 WASAPI）。
- 打包成 .app / .dmg。

## 設計參考

點歌台的介面風格參考了 [輕唱 QingChang](https://github.com/W52M/QingChang) 的設計（深色底、萊姆綠重點色、首頁大卡片）。輕唱沒有開源授權，所以這裡只參考外觀和做法，程式碼全部是 Kara 自己寫的。

## 第三方授權

RtAudio（MIT 風格，`src-tauri/engine/third_party/rtaudio/LICENSE`）、dr_wav（public domain / MIT-0）、symphonia（MPL-2.0，未修改，以套件形式使用）。
