# Kara：家用 KTV（M1 骨架）

一台 Windows 筆電（主機：Intel 10 代、內顯、8 GB 記憶體 + Yamaha URX22C，走 ASIO）同時做三件事。Mac 也能跑，但不是主要目標：

- **點歌台**（筆電螢幕）：首頁大卡片（推薦、歌手、全部歌曲、最近唱過、收藏、掃碼點歌）進到二級頁面，右邊是已點歌曲，底部固定播放列。整個畫面一頁放得下，歌多時用翻頁，不會捲動。
- **電視**（HDMI 外接螢幕）：自動全螢幕。有 MV 就靜音播 MV 並跟著伴奏對時，沒有就放動態背景；下方是大字逐字歌詞和下一句，前奏有倒數，開頭顯示歌名，最後 10 秒預告下一首。沒有任何按鈕。
- **手機點歌**：手機和電腦連同一個 Wi-Fi，掃控制台上的 QR Code 就能點歌、插播、排序、切歌、暫停、調伴奏音量。控制台和所有手機同時可用、即時同步。

技術：Tauri 2（網頁 UI）+ C++17 音訊引擎（RtAudio；Windows 用 ASIO，WASAPI 備援；Mac 用 Core Audio；48 kHz / 128 frames）+ Rust 內建區網伺服器（axum + WebSocket）。

## 在 Windows 上安裝

### 方法 1：下載安裝檔（不用裝開發工具）

每次推上 GitHub，Actions 會自動編一個安裝檔：

1. 到 GitHub 專案的 **Actions → Windows build**，點最新一次成功（綠勾）的執行。
2. 最下面 **Artifacts** 下載 `Kara-Windows`，解壓縮得到 `Kara_0.1.0_x64-setup.exe`，執行安裝。
3. 安裝檔沒有數位簽章，Windows 會跳「Windows 已保護您的電腦」：按「其他資訊 → 仍要執行」。
4. 第一次開 Kara，Windows 防火牆會問是否允許：勾「私人網路」並允許，否則手機連不上。

### 方法 2：從原始碼跑（開發用）

需要先裝（只要裝一次）：[Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)（勾「使用 C++ 的桌面開發」）、[Rust](https://rustup.rs)、[Node.js](https://nodejs.org) 18 以上、Git。然後在 PowerShell：

```powershell
git clone https://github.com/Kenneth0416/kara.git
cd kara
npm install
npm run tauri dev
```

### 音訊設定（第一次）

1. 裝好 Yamaha 的 **Yamaha Steinberg USB Driver**（URX22C 的 ASIO 驅動）。
2. 筆電插電，Windows「設定 → 系統 → 電源」選「最佳效能」。用電池時 CPU 會降頻，容易爆音。
   - 8 GB 記憶體的筆電：唱歌時關掉瀏覽器、遊戲平台、雲端硬碟同步等背景程式。Kara 本身（含電視畫面）大約用 300–500 MB。
   - 還是偶爾爆音的話，可以用免費的 LatencyMon 檢查是哪個驅動卡住（常見是 Wi-Fi 或電源管理），或把 ASIO 緩衝調到 256。
3. Kara 的「聲音設定」：驅動選「ASIO · 建議」，裝置選「Yamaha Steinberg USB ASIO」，按「開啟裝置」。第一次會自動選好並開啟。
4. ASIO 的緩衝大小由 Yamaha 驅動決定：開啟後按「ASIO 設定」打開驅動的設定視窗，先試 128（或「Low Latency」），爆音再改大。改完按一次「開啟裝置」重新開啟。
5. 聲音設定會顯示「ASIO · 2.7 ms · 驅動回報 x ms · 2 路輸入 · xrun 0」。xrun 一直增加就是緩衝太小。

ASIO 不能用時（例如驅動沒裝）可以選「WASAPI」：經過 Windows 混音器，延遲較高，只當備援。WASAPI 下 Kara 會自動把 URX22C 的錄音端點（「Line (…)」）配給麥克風電平。

## 在 Mac 上跑起來（次要）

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

1. **音訊**：「聲音設定」驅動選 ASIO、裝置選「Yamaha Steinberg USB ASIO」，按「開啟裝置」。上方應顯示「48 kHz · 128」。
2. **伴奏**：點「夜車」，喇叭應該出聲。底部進度條會走。
3. **麥克風**：對 3310UH 講話，MIC 1 / MIC 2 電平會動。
4. **延遲**：把一支麥克風靠近 MR5BT，按「量測延遲」，記下「來回延遲 xx ms」。
5. **電視**：接上 HDMI，Windows 按 `Win + P` 選「延伸」（不要「重複」）。2 秒內電視自動全螢幕，看到背景和逐字歌詞。拔掉再插回也應自動回來。沒接電視時勾「沒接電視時用視窗預覽」可在筆電上看電視畫面。
6. **手機點歌**：手機連同一個 Wi-Fi，掃控制台的 QR Code。用兩支手機和控制台同時點歌、插播、調順序、切歌，三邊應該一兩百毫秒內同步。
7. **自己的歌**：按「聲音設定」，在「歌庫」填資料夾路徑（預設 `%USERPROFILE%\Music\Kara`，Mac 是 `~/Music/Kara`），按「掃描」。格式見下面「歌庫格式」。

請把結果回報給我，並附上狀態檔 `session.json`（路徑寫在「聲音設定」最下面；Windows 通常是 `%APPDATA%\app.kara.ktv\session.json`）：

```
驅動 / 裝置名稱顯示：
開啟結果（成功 / 錯誤訊息）：
Yamaha 驅動設定的緩衝：____，Kara 顯示：____ ms，驅動回報：____ ms
唱 5 分鐘後 xrun 數：
來回延遲：____ ms（ASIO 緩衝 64：____ ms）
WASAPI 備援能出聲：可以 / 不行
電視自動全螢幕：可以 / 不行（說明）
手機連線：可以 / 不行（手機型號）
```

## 歌庫格式

兩種都可以放在同一個資料夾，子資料夾也會掃到（最多四層）：

1. **UltraStar 歌包**（優先）：每首一個資料夾，裡面一個 `.txt` 歌譜。會讀 `#TITLE`、`#ARTIST`、`#MP3` 或 `#AUDIO`、`#INSTRUMENTAL`（伴奏，有的話優先播它）、`#VIDEO`、`#VIDEOGAP`、`#COVER`、`#BPM`、`#GAP`，以及音符行（含音高，之後做評分用）。現成的 UltraStar 歌庫可以直接用。
2. **一般音訊檔**：WAV、MP3、M4A、FLAC、OGG。旁邊放同名 `.lrc` 就有歌詞（支援逐字 `<mm:ss.xx>`）、同名 `.jpg/.png` 當封面、同名 `.mp4` 當 MV。檔名可用「歌手 - 歌名」。檔名有「伴奏」「Instrumental」會標成伴奏。

MV 建議用 H.264 的 MP4。電視放不了的影片會自動改用動態背景。

## 歌庫沒有的歌

有三種辦法，都會變成「已點歌曲」裡的一首，用同一個音量滑桿、同一套喇叭。

### 1. 手機上傳（之後每次都能唱）

手機點歌頁的「加歌」分頁：選一個音訊檔（MP3、M4A、WAV、FLAC、OGG，上限 300 MB），可以順便選同名的 `.lrc` 歌詞，填歌名、歌手，按「上傳」。

- 檔案存到歌庫資料夾裡的 `手機上傳/歌手 - 歌名.mp3`，馬上出現在歌庫，可以先點原曲唱。
- 勾「用 AI 去掉人聲」時，背景會用 HTDemucs 做伴奏，存成同資料夾的 `歌手 - 歌名 (伴奏).wav`。做好後歌庫自動換成伴奏版（歌曲 ID 不變，收藏和已點都不受影響），歌庫裡不會多出一首。
- 點歌台的歌曲封面滑過去也有「去人聲」按鈕，舊歌也能做。進度在手機「加歌」分頁和點歌台「聲音設定」裡看得到。
- 自己放進歌庫的歌也適用同樣規則：`X.mp3` 旁邊有 `X (伴奏).wav` 就會播伴奏。UltraStar 歌包沒寫 `#INSTRUMENTAL` 時也會找這個檔。

**AI 去人聲（demucs）安裝，Windows**：Kara 呼叫外部的 `demucs` 指令，要先裝一次（CPU 版 PyTorch，約 1 GB）。在 Kara 資料夾開 PowerShell：

```powershell
powershell -ExecutionPolicy Bypass -File scripts\install-demucs.ps1
```

腳本會用 winget 裝 Python 3.12（如果沒有）、在 `%USERPROFILE%\kara-demucs` 建虛擬環境、裝 PyTorch 和 demucs，最後印出「Device: CPU」就是裝好了。用安裝檔裝 Kara 的話，這個腳本也可以單獨從 GitHub 下載來跑。腳本只有在找到 NVIDIA 顯示卡時才會改裝 CUDA 版（也可以加 `-Cpu` 或 `-Cuda` 指定）。

在沒有獨立顯示卡的筆電上，Kara 這樣做，讓去人聲不影響唱歌：

- 用 `htdemucs` 單一模型，每段 7 秒處理，大約佔 1–2 GB 記憶體，8 GB 的電腦夠用。
- 只用一半的 CPU 執行緒（4 核 8 緒的 10 代 i5 用 4 個），而且用「低於正常」的優先權跑，音訊和畫面永遠先拿到 CPU。
- 正在唱歌時，新的去人聲工作先排隊，等這首唱完或按暫停才開始（已經在跑的會繼續，只是用低優先權）。手機和點歌台會顯示「等這首唱完再做」。想要唱歌時也繼續做，在「聲音設定 → AI 去人聲」勾「唱歌時也繼續做」。
- 一首 4 分鐘的歌在 10 代 i5 上估計要幾分鐘（還沒實測），建議在唱歌前先把要唱的歌做好。

有 NVIDIA 顯示卡的電腦會自動改用 GPU 和品質較好的 `htdemucs_ft`。想自己指定可設環境變數 `KARA_DEMUCS_MODEL`（例如 `htdemucs_ft`）、`KARA_DEMUCS_THREADS`（執行緒數），或 `KARA_DEMUCS_DEVICE=cpu`。

**Mac（舊方法）**：2017 Intel Mac 上 PyTorch 最後一版是 2.2.2，要用 Python 3.11：

```bash
brew install python@3.11
python3.11 -m venv ~/kara-demucs
~/kara-demucs/bin/pip install "torch==2.2.2" "torchaudio==2.2.2" "numpy<2" soundfile demucs
~/kara-demucs/bin/demucs --help     # 印出說明就是裝好了
```

Kara 會自動找 `~/kara-demucs/bin/demucs`（Windows：`~/kara-demucs/Scripts/demucs.exe`）、PATH，或環境變數 `KARA_DEMUCS` 指定的路徑，裝好不用重開。第一次執行會下載 HTDemucs 模型（約 80 MB）。在 2017 MacBook Pro 上用 CPU 跑，一首 4 分鐘的歌估計要幾分鐘（還沒實測），期間電腦會比較忙，建議別在唱歌時做。

### 2. 手機用藍牙直接播（Windows，臨時歌曲）

Windows 10 2004 以後可以當藍牙喇叭（系統的 AudioPlaybackConnection 功能），Kara 已經內建，不用另外裝 App。iPhone 和 Android 都可以。

只要設定一次：

1. 安裝免費的 [VB-Cable](https://vb-audio.com/Cable/)（解壓後以系統管理員執行 `VBCABLE_Setup_x64.exe`，裝完重開機）。
2. Windows「設定 → 系統 → 音效 → 輸出」選 **CABLE Input**。這樣手機的歌不會直接從喇叭出來，而是進 Kara，用 Kara 的音量滑桿、走同一條 ASIO 輸出。（Kara 自己走 ASIO，不受這個設定影響。）
3. Windows「設定 → 藍牙與裝置 → 新增裝置」配對手機。
4. Kara「聲音設定 → 歌庫沒有的歌」勾「開啟藍牙接收」。下面會顯示配對過的手機；VB-Cable 沒裝或預設輸出不對時會用紅字提醒。

之後：在點歌台或手機點歌頁的「加歌」分頁，按自己手機的名字「連線」，手機的聲音就改從電腦出來，播手機裡任何 App 的歌都行。按「中斷」或在手機上關藍牙就結束。

- 只有按了「連線」才會連，不會自動搶走在場其他人已配對手機的聲音（Windows 的 AudioPlaybackConnection 要電腦這邊主動開啟連線才會有聲音）。

- 沒在唱歌時，手機一連上就直接播。
- 正在唱別首時不會打斷：點歌台上方和手機會出現「藍牙來歌 · 插播」。
- 手機斷開藍牙或按「切歌」就結束。電視顯示「(手機名) 藍牙播放」，沒有歌詞。
- 藍牙本身有約 0.2 秒延遲，只影響按播放到出聲，不影響麥克風。
- 注意：預設輸出改成 CABLE Input 之後，Windows 的其他聲音（例如瀏覽器）也會進 Kara，只有在播藍牙臨時歌曲時才聽得到。

### 3. iPhone 用 AirPlay 直接播（只有 Mac）

shairport-sync 不能在 Windows 上跑，所以 Windows 版用上面的藍牙取代 AirPlay，點歌台和手機上的 AirPlay 選項會自動藏起來。

Mac 本身不能當藍牙喇叭收手機的音樂，所以 Mac 上用 AirPlay。Apple 內建的「AirPlay 接收器」只支援 2018 年以後的 Mac，Kara 改用開源的 [shairport-sync](https://github.com/mikebrady/shairport-sync)（MIT 授權，獨立程式，不編進 Kara），聲音直接進 Kara 引擎，不用裝 BlackHole 之類的虛擬音效卡。

```bash
brew install shairport-sync     # Intel Mac 會從原始碼編譯，要等一陣子
```

然後在點歌台「聲音設定 → 歌庫沒有的歌」勾「開啟 AirPlay 接收」。iPhone 控制中心 → AirPlay → 選「Kara KTV」，播手機裡任何 App 的歌。

- 沒在唱歌時，手機一開始 AirPlay 就直接播。
- 正在唱別首時不會打斷：點歌台上方和手機會出現「AirPlay 來歌 · 插播」，按下去排到下一首。
- 臨時歌曲沒有長度，不會自動結束；手機停止 AirPlay 或按「切歌」就結束。暫停只是靜音。
- 電視顯示手機傳來的歌名，沒有歌詞。
- AirPlay 本身有約 2 秒延遲，這只影響手機按播放到出聲的時間，不影響麥克風。
- 用 5100 埠（避開 macOS 內建 AirPlay 接收器的 5000/7000），可用 `KARA_AIRPLAY_PORT` 改。macOS 問是否允許連入連線時請允許。
- Android 手機沒有 AirPlay，請用上傳，或第 3 種。

### 4. 外部音源裝置（藍牙接收器、線路輸入）

點歌台「聲音設定 → 外部音源裝置」選一個輸入，之後「插播外部音源」就把它當成一首歌播。

- **Mac**：接一個藍牙音訊接收器（輸出接到 USB 音效卡）或任何有輸入的裝置。URX22C 的兩路輸入是給麥克風的，不建議拿來接手機。
- **Windows**：外部音源一律走 WASAPI（主音訊用 ASIO 也一樣）。可以選任何輸入，或直接選一個輸出裝置，Kara 會錄它正在放的聲音（WASAPI loopback）。手機藍牙請用上面第 2 種。
- 不同裝置的時鐘不同步，Kara 會保持約 100 ms 緩衝並微調取樣率（±0.5%，聽不出來）。「聲音設定」會顯示緩衝和斷音次數。

### 尚未支援

- 錄音和 Ducker：Kara 目前還沒有錄音功能，Ducker 由 URX22C 硬體處理；臨時歌曲走和伴奏同一條路，之後加上錄音時會一起錄到。
- 以上在 Linux 雲端環境用模擬程式測過（假的 shairport-sync、demucs、藍牙連線），Windows 版有在 GitHub Actions 上編譯，還沒在真的 Windows、iPhone 上試。

## 介面風格

點歌台右上角的「風格」可以換 9 種介面，點歌台、電視和所有手機會一起換，選擇會記在 `kara-user.json`：

輕唱（預設）、霓虹招牌、包浩斯、新粗野主義、水墨宣紙、卡帶音響、城市流行、孔版印刷、空間玻璃。

- 字型從 Google Fonts 載入；沒有網路時會改用系統字型（Mac：蘋方、宋體、楷體；Windows：微軟正黑體、新細明體、標楷體），版面不變。
- 「空間玻璃」的背景顏色跟著正在唱的歌變。它的玻璃模糊最吃顯示卡，用內顯的筆電如果電視畫面卡頓，在風格面板勾「關閉玻璃模糊」，或改用其他風格。
- 新增風格：在 `src/shared/theme.ts`、`src-tauri/src/core.rs` 的 `THEMES` 和 `phone.html` 加上同一個 id，再到 `src/console/themes.css`、`src/tv/themes.css`、`phone.html` 各寫一段樣式。

## 手機連不上時

- 確認手機不是用行動網路，也不是連「訪客 Wi-Fi」（很多路由器會隔離訪客裝置）。
- Windows：第一次開 Kara 時防火牆問的要勾「私人網路」。如果當時按了取消，到「Windows 安全性 → 防火牆與網路保護 → 允許應用程式通過防火牆」把 Kara 的「私人」打勾。家裡 Wi-Fi 的網路設定檔要是「私人」，不是「公用」。
- Mac：「系統設定 → 網路 → 防火牆」若開著，允許 Kara（或開發時的終端機）接受連入連線。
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
  src/server.rs      手機點歌伺服器（HTTP + WebSocket + QR Code + 上傳）
  src/airplay.rs     AirPlay 接收（Mac：啟動 shairport-sync，讀它的 PCM 和歌名）
  src/bluetooth.rs   藍牙接收（Windows：AudioPlaybackConnection，聲音經 VB-Cable 進引擎）
  src/separate.rs    AI 去人聲工作佇列（呼叫 demucs；CPU 限執行緒、低優先權，唱歌時排隊）
scripts/
  install-demucs.ps1 Windows 一鍵安裝 demucs（預設 CPU 版）
.github/workflows/
  windows.yml        每次推送自動編 Windows 安裝檔
  src/phone.html     手機點歌頁（內嵌進 App）
  src/lib.rs         Tauri 指令、電視視窗自動偵測與全螢幕
src/
  console/           控制台（themes.css：各風格樣式）
  tv/                電視畫面（themes.css：各風格的歌詞和背景）
  shared/lrc.ts      LRC 歌詞解析（含逐字）
  shared/theme.ts    風格清單、字型載入、套用風格
```

測試：`npm test`（歌詞解析）、`cd src-tauri && cargo test --lib`（點歌佇列）。

除錯用環境變數：`KARA_MUSIC_DIR`（歌曲資料夾）、`KARA_TV_PREVIEW=1`（啟動就開電視預覽）、`KARA_ROOM_KEY`（固定房間代碼）、`KARA_SHAIRPORT`、`KARA_DEMUCS`（指定程式路徑）、`KARA_DEMUCS_MODEL`、`KARA_DEMUCS_THREADS`、`KARA_DEMUCS_DEVICE=cpu`、`KARA_AIRPLAY_PORT`。

## 目前還沒做（之後的里程碑）

- 升降 Key（signalsmith-stretch）。（AI 去人聲已加入，見「歌庫沒有的歌」。）
- 娛樂評分：引擎上做即時音高偵測，對照 UltraStar 音高（沒有歌譜時用去人聲後的人聲音軌抽旋律）。分數只在電視上短暫顯示。
- 音訊介面熱插拔（拔掉 URX22C 後自動等它回來）。
- ASIO 驅動要求重設時（在驅動設定裡改了緩衝或取樣率）自動重新開啟；目前要手動按「開啟裝置」。
- 安裝檔數位簽章、自動更新。Mac 的 .app / .dmg。

## 設計參考

點歌台的介面風格參考了 [輕唱 QingChang](https://github.com/W52M/QingChang) 的設計（深色底、萊姆綠重點色、首頁大卡片）。輕唱沒有開源授權，所以這裡只參考外觀和做法，程式碼全部是 Kara 自己寫的。

## 第三方授權

RtAudio（MIT 風格，`src-tauri/engine/third_party/rtaudio/LICENSE`）、Steinberg ASIO SDK 介面檔（`src-tauri/engine/third_party/rtaudio/asio/`，隨 RtAudio 6.0.1 附帶的版本；ASIO 是 Steinberg Media Technologies GmbH 的商標。Steinberg 對 ASIO SDK 有自己的授權條款，自用沒問題；如果之後要公開散佈 Kara，要先確認 ASIO SDK 的授權）、dr_wav（public domain / MIT-0）、symphonia（MPL-2.0，未修改，以套件形式使用）。

選用的外部程式（使用者自己安裝，Kara 只是執行它們，不隨附）：shairport-sync（MIT）、demucs（MIT）與 PyTorch（BSD）、VB-Cable（VB-Audio 的捐贈軟體）。

## KTV 內嵌雙音軌試用版

啟動前設定 `KARA_MUSIC_DIR` 為歌曲根目錄，`KARA_FFMPEG` 為可信的 FFmpeg 完整路徑（需含 libx264）。若未指定則找 ffmpeg。無外接電視時可設定 `KARA_TV_PREVIEW=1`。Windows 編譯需 MSVC C++ 工具及 Rust，使用 `npm ci` 後執行 `npm run tauri -- build --no-bundle`。FFmpeg 需另外提供。

- 讀取 MKV、MPG、MPEG。以「歌手-歌名-語言-分類」解析，支援搜尋「國語」或「粵語」。會略過帶有 BaiduPCS-Go 續傳標記的影片。下載新歌後重新掃描。
- 在聲音設定選擇可用裝置並開啟。播放中的按鈕顯示目前模式。按「伴奏」或「原唱」切換。預設第 1 軌為原唱、第 2 軌為伴奏。若標記相反，在控制台按「對調」，程式會依歌曲路徑記住設定。單音軌不顯示切換按鈕。
- 僅處理前兩條音軌，每首上限 15 分鐘。整首影片會先在系統暫存目錄轉成無聲 H.264 MP4，音訊另解碼至記憶體，載入時需等待。原始檔不會變動。播放時電視使用原畫面的歌詞，未另行辨識字幕。
- 手機點歌需在可信任的同一區網使用。音訊與電視輸出需另做硬體測試。

測試用 `npm test`、`cargo test --manifest-path src-tauri/Cargo.toml --lib`。若要測實際影片，設好 `KARA_FIXTURE` 指向本機雙音軌影片，另執行 `cargo test --manifest-path src-tauri/Cargo.toml --lib -- --ignored --test-threads=1`。單軌測試只跑 real_file 並設 KARA_SINGLE=1。
