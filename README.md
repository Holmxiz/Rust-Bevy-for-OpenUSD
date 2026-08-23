# Unitree Go2 USD → Rust + Bevy Demo

## 1. 项目简介

本项目是一个独立的 Rust + Bevy 3D Demo，用于把 Unitree Go2 的公开 USD 模型接入 Bevy 并完成渲染。最终窗口、场景层级、网格、材质、相机、选择交互和关节可视化均由 Rust + Bevy 实现；Python/OpenUSD 只用于可重复的离线/启动时预处理。

仓库提交了可复现的 `assets/generated/go2.bevyusd`，因此克隆后无需先安装 OpenUSD 就能直接运行。下载源 USD 后，程序会优先在启动时重新转换源模型；也可通过 `--asset` 指定任意 USD-family 文件。

![Go2 在 Bevy 中的运行效果](runtime_check.png)

> 截图来自几何/材质阶段的运行验证；当前代码在此基础上增加了 USD→Bevy Entity 映射、关节检查与控制面板。

## 2. 项目结构

```text
Rust-Bevy-for-OpenUSD/
├── Cargo.toml
├── Cargo.lock
├── src/                         # Bevy 应用、USD 运行时加载与交互
├── tools/
│   ├── download_model.py        # 固定版本模型下载与 SHA-256 校验
│   ├── import_usd.py            # OpenUSD → .bevyusd 自动转换
│   ├── run_diagnostics.ps1      # 一键导入、格式检查和测试
│   ├── test_import_usd.py
│   └── fixtures/
├── assets/
│   ├── generated/go2.bevyusd   # 已提交的可复现运行时资产
│   ├── environment_maps/        # Bevy 环境光资源
│   └── source/                  # 下载的原始 USD（默认不提交）
├── THIRD_PARTY_NOTICES.md
├── runtime_check.png
└── README.md
```

## 3. 环境要求与版本

最低运行条件：支持 Vulkan、DirectX 12 或 Metal 的图形环境，以及 Rust 工具链。首次编译需要联网下载 crates；依赖已由 `Cargo.lock` 锁定。

本次验证环境与精确版本：

| 组件 | 版本 | 用途 |
|---|---:|---|
| Rust / Cargo | 1.98.0 | 编译最终 Bevy 程序 |
| Rust edition | 2024 | 项目 edition |
| Bevy | 0.19.1 | 渲染、ECS、UI、资源加载 |
| bevy_panorbit_camera | 0.35.0 | 轨道相机 |
| Avian3D | 0.7.0 | 刚体/关节组件表示 |
| serde / serde_json | 1.0.229 / 1.0.151 | 中间格式头部序列化 |
| thiserror | 1.0.69 | 资源加载错误 |
| Python | 3.12.10（已验证） | 下载与 USD 预处理 |
| OpenUSD Python bindings | 25.11（已验证） | USD stage composition 与数据读取 |

只运行仓库内的预生成资产时，不需要 Python 或 OpenUSD。重新导入源 USD 时，Python 必须能执行 `from pxr import Usd`。Windows 上也可以把 OpenUSD 根目录写入 `OPENUSD_ROOT`；程序会自动追加其 `lib/python`、`bin` 和 `lib`。

## 4. 模型下载方式

模型来自 Unitree Robotics 的公开 `unitree_model` 数据集：

- 当前官方数据集：<https://huggingface.co/datasets/unitreerobotics/unitree_model>
- 官方 GitHub 镜像（README 已说明后续转到 Hugging Face）：<https://github.com/unitreerobotics/unitree_model>
- 本项目固定上游 revision：`73056f1a1c2563d00937ee6bf1fcfe69aef30a1b`

在项目根目录执行：

```powershell
python tools/download_model.py
```

脚本只下载 Go2 所需的四个 USD 文件，并逐个校验 SHA-256；已有文件哈希不符时不会静默覆盖，可显式使用 `--force`。模型采用 Unitree 的 BSD-3-Clause 许可证，详见 `THIRD_PARTY_NOTICES.md`。

## 5. 模型文件位置

下载后入口文件为：

```text
assets/source/Go2/usd/configuration/go2_description_physics.usd
```

该 layer 组合基础几何与物理描述。其他相关文件保持官方目录结构：

```text
assets/source/Go2/usd/go2.usd
assets/source/Go2/usd/configuration/go2_description_base.usd
assets/source/Go2/usd/configuration/go2_description_sensor.usd
```

生成的 Bevy 运行时资产位于 `assets/generated/go2.bevyusd`。启动时临时转换产物写入 `assets/generated/runtime/`，该目录已被 Git 忽略。

## 6. 预处理步骤

`.bevyusd` 是本项目的自定义中间格式：JSON 头保存 prim 层级、local transform、材质、刚体、碰撞体元数据、关节、资源依赖与诊断摘要，连续二进制区保存 position、normal、UV 和 `u32` index。它不是手工导出文件，完整生成脚本已提交。

```powershell
# 1. 下载并校验模型
python tools/download_model.py

# 2. 让 Python 能导入 pxr；如已安装到当前 Python，可跳过此环境变量
$env:OPENUSD_ROOT = "C:\path\to\OpenUSD"
$env:PYTHONPATH = "$env:OPENUSD_ROOT\lib\python"
$env:PATH = "$env:OPENUSD_ROOT\bin;$env:OPENUSD_ROOT\lib;$env:PATH"

# 3. 严格模式重新生成中间资产
python tools/import_usd.py `
  assets/source/Go2/usd/configuration/go2_description_physics.usd `
  assets/generated/go2.bevyusd `
  --strict
```

转换器调用官方 OpenUSD 完成 subLayer、reference、payload 和 instance composition，再提取 Bevy 所需数据。转换过程不依赖个人电脑绝对路径。

## 7. 编译和运行命令

开箱即用流程：

```powershell
git clone https://github.com/Holmxiz/Rust-Bevy-for-OpenUSD.git
cd Rust-Bevy-for-OpenUSD
cargo run --release
```

未下载源 USD 时，应用自动加载仓库内 `assets/generated/go2.bevyusd`。已下载默认源 USD 时，应用会在启动时调用转换器，然后加载本次生成的 runtime asset。

显式指定 USD：

```powershell
cargo run --release -- --asset assets/source/Go2/usd/go2.usd
```

也可以设置 `GO2_USD_PATH`：

```powershell
$env:GO2_USD_PATH = "D:\models\Go2\usd\go2.usd"
cargo run --release
```

已缓存全部 crate 后可使用 `cargo run --release --offline`。如果指定的 USD 无法读取，但仓库内预生成资产存在，应用会在状态面板说明原因并安全回退。

相机操作：左键拖拽旋转，右键拖拽平移，滚轮缩放。部件使用单击、`[` / `]` 或左右方向键选择，`Esc` 清除。`J` 显示关节；`,` / `.` 切换关节；`-` / `=` 调节 revolute joint；`R` 复位。`F8` 重新验证当前场景，`F9` 显示/隐藏诊断报告。

## 8. 已实现功能

- Rust + Bevy 完成最终渲染，Go2 整体比例、姿态与主要部件相对位置正确。
- 保留 USD prim 父子层级、local transform、Mesh 对应关系和原始 prim path。
- 支持 `.usd`、`.usda`、`.usdc`、`.usdz`，由 OpenUSD 处理 layer、reference、payload 和 instance。
- Z-up → Bevy Y-up；保留非均匀缩放；结合 USD orientation 与变换行列式修正负缩放 winding。
- 凹/凸多边形三角化、`holeIndices`、normal、indexed primvar、UV、material subset。
- 按 position/normal/UV 元组生成 indexed Bevy Mesh，保留 UV seam 和 hard normal。
- 读取 `UsdShade` binding 与已知 OmniPBR 常量，映射到 `StandardMaterial`；不能转换时使用统一 fallback。
- HDRI 环境光、三套灯光/环境预设、强度与方向控制、天空/纯色背景。
- 部件拾取、高亮、prim path/mesh path/material subset/层级显示。
- USD rigid body、mass property、fixed/revolute joint 和 drive 参数映射到 Avian 组件。
- 关节标记、检查器与 transform-authoritative kinematic 前向运动学预览。
- 自动诊断节点、mesh part、顶点、三角形、依赖路径、缺失资源和不支持内容。
- Python 回归测试和 19 个 Rust 单元测试（包含新增 CLI asset 参数测试）。

默认 Go2 资产统计：169 个层级节点、33 个 mesh part、1,195,896 个顶点、19 个刚体、27 个碰撞体定义、12 个 revolute joint 和 6 个 fixed joint。

## 9. 未实现功能

- 完整 OpenUSD parser/composition parity；预处理依赖官方 OpenUSD。
- 纹理采样图、任意 MDL、MaterialX 和自定义 shader graph。
- skeleton animation、blend shape、USD camera/light、time sample。
- collider 实例化、动力学重力、接触响应和 solver-driven motor。
- revolute/fixed 之外的 USD joint schema。
- Catmull-Clark/Loop limit-surface tessellation。
- 一般矩阵 shear、动画 transform 与非米制资产的自动几何缩放。

## 10. 已知问题

- 官方 Go2 USD 的纹理/复杂 shader 网络没有完整还原；已知 PBR 常量会转换，其余材质使用 `StandardMaterial` fallback。结果保留零件颜色和可辨识度，但与 Isaac/Omniverse 的最终材质外观不完全一致。
- 碰撞体目前只序列化为元数据，不创建 Avian `Collider`。刚体保持 kinematic，关节 solver 默认禁用，以避免预览时物理回写与手动前向运动学争抢 Transform。
- 导入姿态可能位于 USD 声明的 joint limit 外；界面仍显示/保存 limit，但不会在首次控制时强制跳到边界。
- 运行时转换需要匹配当前 Python ABI 的 OpenUSD bindings；如果 `pxr` 不可用，直接运行仍会回退到已提交资产。
- `metersPerUnit` 已记录，但当前几何转换针对 Go2 的 Z-up、1 meter/unit 数据验证。

## 11. 技术路线选择

采用 `USD → Python/OpenUSD → 自定义 .bevyusd → Rust/Bevy`，而不是在两天内实现完整 Rust USD parser，也没有把手工导出的 glTF 当作唯一交付物。

选择理由：OpenUSD 负责最容易出错的 composition；Python 转换脚本便于诊断复杂 primvar、subset 和物理 schema；自定义二进制容器比 JSON-only 小，并能精确保留 prim path、层级、物理元数据及验证摘要；Rust 侧 AssetLoader 负责边界检查、Bevy Mesh/Material/Entity 创建和全部最终渲染。仓库内预生成资产让评审者无需配置 OpenUSD 即可先看到结果，而下载与重建脚本保证来源可追溯、流程可复现。

## 12. 测试和验证

完整检查：

```powershell
# OPENUSD_ROOT 可省略，只要当前 python 已能 import pxr
$env:OPENUSD_ROOT = "C:\path\to\OpenUSD"
powershell -ExecutionPolicy Bypass -File tools/run_diagnostics.ps1
```

该脚本依次执行严格 Go2 导入、8 个 Python 测试、`cargo fmt -- --check` 和 Rust 测试。也可单独执行：

```powershell
python -m unittest tools/test_import_usd.py -v
cargo fmt -- --check
cargo test --offline
```

最终还通过实际 Bevy 窗口检查模型可见性、朝向、比例、层级、相机、拾取、高亮、灯光、关节控制和运行时诊断；`runtime_check.png` 保存了渲染验证记录。

## 13. AI 使用说明

- **使用的 AI 工具：** OpenAI Codex（GPT-5 系列，Codex desktop）。未记录使用其他代码生成工具。
- **AI 参与的工作：** 分析题目与 USD 技术路线，辅助生成/审查 Rust Bevy 系统、Python 转换器、诊断测试、下载脚本和 README，协助定位路径、资产加载、几何索引、关节变换与可复现性问题。
- **AI 辅助生成的代码：** `src/` 下的 USD asset loader、启动加载、诊断 UI、部件选择、场景控制和关节控制模块，以及 `tools/import_usd.py`、`tools/download_model.py`、自动化测试与诊断脚本均使用了 AI 辅助。最终提交前进行了格式化、编译和测试验证。
- **人工修改/确认：** 人工提供任务约束与目标账号，准备并运行 Unitree/OpenUSD 环境，确认技术取舍和交互目标，并通过实际窗口检查最终渲染。当前未提交工作区没有可审计的逐行历史，无法诚实区分更细粒度的人工作者归属，因此不虚构具体行号或比例。
- **AI 的错误或不适用建议：** 早期方案把源模型固定在仓库外 `../USD`，并在代码/脚本中假定 `E:\OpenUSD`，导致他人克隆后不可复现；还曾把“每次启动强制重新转换”当作唯一入口，使未安装 OpenUSD 的评审者无法直接运行。最终改为仓库内相对路径、`--asset`/环境变量覆盖、固定版本下载脚本和预生成资产回退。早期运行界面还把物理元数据标成完全跳过，当前实现已改为保留并映射 Avian 刚体/关节组件。
- **最终结果验证：** 对固定 Go2 模型运行 strict import；执行 Python 与 Rust 自动化测试；执行 Rustfmt；用 Bevy 窗口人工检查模型、相机、选择、高亮、材质、灯光、关节与诊断面板；并验证在源 USD 缺失时仍能加载仓库内 `.bevyusd`。

## 第三方资源

Unitree Go2 模型与 Pisa HDRI 派生资源的来源、许可和转换说明见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 与 `assets/environment_maps/info.txt`。
