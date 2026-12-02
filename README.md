# Kara：家用 KTV（M1 骨架）

一台 Mac（之後也支援 Windows）同時做三件事：

- **控制台**（Mac 螢幕）：點歌、已點歌曲排序、播放控制、音訊裝置、手機點歌 QR Code。
- **電視**（HDMI 外接螢幕）：自動全螢幕，只顯示背景畫面和兩行逐字歌詞，沒有任何按鈕。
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
7. **自己的歌**：在「歌曲資料夾」填資料夾路徑（預設 `~/Music/Kara`），按「掃描」。目前支援 WAV，旁邊放同名 `.lrc` 就有歌詞（支援逐字 `<mm:ss.xx>` 標記）。檔名可以用「歌手 - 歌名.wav」。

請把結果回報給我：

```
裝置名稱顯示：
開啟結果（成功 / 錯誤訊息）：
緩衝 128 時 xrun 數：
來回延遲：____ ms（緩衝 64：____ ms）
電視自動全螢幕：可以 / 不行（說明）
手機連線：可以 / 不行（手機型號）
```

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
  src/core.rs        曲庫、點歌佇列、播放時鐘（控制台和手機共用）
  src/server.rs      手機點歌伺服器（HTTP + WebSocket + QR Code）
  src/phone.html     手機點歌頁（內嵌進 App）
  src/lib.rs         Tauri 指令、電視視窗自動偵測與全螢幕
src/
  console/           控制台
  tv/                電視畫面
  shared/lrc.ts      LRC 歌詞解析（含逐字）
```

測試：`npm test`（歌詞解析）、`cd src-tauri && cargo test --lib`（點歌佇列）。

除錯用環境變數：`KARA_MUSIC_DIR`（歌曲資料夾）、`KARA_TV_PREVIEW=1`（啟動就開電視預覽）、`KARA_ROOM_KEY`（固定房間代碼）。

## 目前還沒做（之後的里程碑）

- MP3 / FLAC / M4A 解碼、AI 去人聲（HTDemucs）、升降 Key（signalsmith-stretch）。
- 電視播放歌曲 MV 或背景影片（目前是動態背景代替）。
- Windows 版用 ASIO（目前 Windows 編譯走 WASAPI）。
- 打包成 .app / .dmg。

## 第三方授權

RtAudio（MIT 風格，`src-tauri/engine/third_party/rtaudio/LICENSE`）、dr_wav（public domain / MIT-0）。
