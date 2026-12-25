# 资源回归基准 / Resource regression benchmark

GC、预算、标签回收相关改动后复跑三场景，确认资源机制没有退化。
Run the three scenarios after any GC / budget / tab-reclamation change.

## 口径 / Scope

- Linux + WebKitGTK + Xvfb 口径，只验证机制与相对量级。产品平台是
  Windows WebView2 / macOS WKWebView，**本基准数字不能用于对外宣传**，
  双平台真机数字另测。
- 内存为进程树 PSS（`/proc/<pid>/smaps_rollup`），CPU 为进程树 ticks 差分
  （100% = 1 核）。测试页为本地确定性页面，不依赖外网。
- 松针设置加速：`loaded_cap=7`（默认）、`warm_min=1`、`cold_min=2`
  （默认 3/15）；Chrome Memory Saver 最高档同样加速到 2 分钟丢弃
  （`state=2, aggressiveness=2, time_before_discard_in_minutes=2`，写入
  Local State 并在运行后校验保留）。加速只改等待时间，不改机制。

## 运行 / Run

```bash
# E2E 驱动只在 debug_assertions 下编译，正式 release 没有；
# 用 release 优化 + debug_assertions 构建，内存数字才可比。
RUSTFLAGS="-C debug-assertions=on" cargo build --release --locked --manifest-path src/Cargo.toml

python3 bench/bench.py pinea30 pinea-runaway chrome30-max
```

- 环境变量：`PINEA_BIN`（默认 `target/release/pinea`）、`CHROME_BIN`
  （默认 `google-chrome-stable`）、`BENCH_OUT`（默认 `bench/out/`）、
  `BENCH_DISPLAY`（默认 `:99`，无 Xvfb 时脚本自动拉起）、
  `IDLE_STEPS`（chrome30 闲置采样步数，默认 5×30s）。
- 结果写 `BENCH_OUT`：`results.json`、`samples.csv`、`beacons.log`、
  各场景日志。结束时按阈值自检，退出码 0 通过、1 有阈值未过。
- 可选场景：`chrome30-default`（Chrome 默认配置）、`chrome-runaway`
  （Chrome 最高档失控对照）。

## 三场景 / Scenarios

| 场景 | 内容 | 关键读数 |
|---|---|---|
| `pinea30` | 30 个重型标签（32MB 堆 + 3000 DOM，30 个 loopback 源）打开、闲置 150s、逐个恢复冷标签 | 各阶段 PSS、loaded/cold、面板 total_mb、恢复峰值 |
| `pinea-runaway` | 1 个失控页（25MB/s 泄漏至 900MB + rAF/定时器忙等）+ 10 个轻标签，前台 70s 后切走隐藏 200s | 前台/隐藏 PSS、回收率、隐藏后 loaded |
| `chrome30-max` | 同 pinea30 页集，Chrome Memory Saver 最高档 | 闲置 PSS 对照、pref 是否保留 |

## 阈值 / Thresholds

比例阈值，跨机器可比；绝对参考数字见 `baseline.json`。

- `pinea30`：各阶段 loaded ≤ cap；面板 total_mb 与外部 PSS 偏差 ≤10%；
  恢复期 tick 峰值 ≤ 闲置 PSS ×1.30。
- `pinea-runaway`：隐藏 200s 后 PSS ≤ 前台 ×0.45（回收 ≥55%）；
  隐藏后 loaded ≤2。
- `chrome30-max`（与 pinea30 同跑时）：Memory Saver pref 保留；
  松针闲置 PSS < Chrome 闲置 PSS。

阈值由 2026-12-25 dev1 实测校准：修复前数据（面板高估 73–80%、
恢复峰值 +75%）会被上述阈值判失败，修复后（偏差 <0.2%、峰值 +5.7%）
通过。改阈值须附实测依据，不许为过检放宽。

## 基线 / Baseline

`baseline.json` 为 2026-12-25 dev1（Debian 13，4 vCPU / 8GB，Xvfb
1440x900，WebKitGTK 2.54.5，Chrome 158）参考值，含 P0 修复
（PR #32）前后对照。单次运行、无置信区间；量级差异可信，
几个百分点的差异不下结论。
