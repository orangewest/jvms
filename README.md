# jvms

Windows 上的 JDK 版本管理工具 —— **切换版本永远不需要管理员权限**。

`jvms` 把 `JAVA_HOME` 和 `PATH` 在初始化时一次性指向固定路径 `C:\jdk`，此后切换 JDK 只是重建这个 `C:\jdk` 目录联接（Junction）。Junction 普通用户就能创建，所以日常切换、增删版本都不再弹 UAC。只有首次安装（`init`）这一步需要管理员权限。

## 下载

从 [GitHub Releases](https://github.com/orangewest/jvms/releases) 下载对应架构的压缩包，解压得到 `jvms.exe` 即可（绿色单文件，无需安装）。

| 架构 | 下载 |
| --- | --- |
| Windows x64 | [jvms-Windows-x64.zip](https://github.com/orangewest/jvms/releases/latest/download/jvms-Windows-x64.zip) |
| Windows arm64 | [jvms-Windows-arm64.zip](https://github.com/orangewest/jvms/releases/latest/download/jvms-Windows-arm64.zip) |

> 也可自行从源码构建：见文末「从源码构建」。

## 工作原理

1. **初始化（一次性，需管理员）**：把系统 `JAVA_HOME` 固定为 `C:\jdk`，把系统 `PATH` 最前面插入 `C:\jdk\bin`，并备份原始环境配置以便卸载还原。
2. **当前链接**：`C:\jdk` 是一个指向 store 中某个 JDK 发行版的 Junction。`JAVA_HOME` 恒等于此路径。
3. **切换**：重建 `C:\jdk` 这个 Junction 的指向，不修改任何环境变量 —— 因此不需要管理员权限。

## 安装

`jvms` 是**绿色便携**的：把它放到任意「普通用户可写、非临时」的目录即可，推荐 `C:\jvms\`。

1. 把 `jvms.exe` 放到目标目录（如 `C:\jvms\`）。
2. 在该目录打开终端，执行一次初始化：

   ```powershell
   jvms init
   ```

   `init` 会主动请求管理员权限（弹 UAC），完成后环境变量即接管到位。**重开终端**使其生效。

> 不要放在 `target/`、`temp/` 等会被清理或不可写的目录中 —— `init` 会拒绝并给出提示。

## 使用

```text
jvms <COMMAND>

Commands:
  init                接管环境：配置 JAVA_HOME 与 PATH（需管理员，仅此一次）
  use <ALIAS>         切换到指定版本（别名 s）
  ls                  列出仓库中的所有 JDK（别名 list）
  add <PATH>          把一个已解压的 JDK 目录纳入仓库
  rm <ALIAS>          从仓库删除一个 JDK
  doctor [--fix]      检查环境配置是否正常（--fix 修复变量层问题，需管理员）
  uninstall           还原环境变量并移除当前链接（保留仓库）
  config              查看与修改配置（store / link 目录）
  help                打印帮助
```

### 自定义 store 与 link 目录

`store`（JDK 仓库）与 `link`（`JAVA_HOME` 所指的 Junction 路径）都可自定义，
配置写在安装根目录下的 `jvms.json`：

```json
{ "store": "D:\\jvms-store", "link": "D:\\jdk" }
```

- **`store`**：可随时改（`jvms config set store <路径>`）。改路径不会迁移已有 JDK，
  仅更新配置；当前活动链接若指向旧仓库，必要时重新 `jvms use <别名>`。
- **`link`**：被烤进系统 `JAVA_HOME` 与 `PATH`，**已初始化后锁定**。更换 link 必须
  重新执行 `jvms init`（可多次执行；旧 link 的 Junction 与 PATH 条目会被清理）。

```powershell
jvms config show            # 打印当前生效配置及每项来源
jvms config get store       # 读取单项
jvms config set store D:\jvms-store
jvms config set link D:\jdk # 仅未初始化时可执行
jvms config reset link      # 重置为默认
```

`jvms init` 改为**交互式**：依次询问 store（默认 `安装根目录\store`）与 link
（默认 `C:\jdk`），回车即用默认、输入即自定义，最后把结果写入 `jvms.json`。
若文件不存在，`init` 会按默认值生成。

### 典型流程

```powershell
# 1. 把解压好的 JDK 纳入仓库（别名 jdk8）
jvms add D:\downloads\jdk-8u401-windows-x64 -m

# 2. 切换生效
jvms use jdk8          # 也可简写 jvms s jdk8

# 3. 查看仓库里有哪些版本
jvms ls

# 4. 验证
java -version
```

### 把 JDK 加入仓库 `add`

```powershell
jvms add <JDK根目录> [--alias 别名] [-m]
```

- `<JDK根目录>`：其下必须存在 `bin\java.exe`，否则视为非法发行版。
- `--alias`：自定义短标识，省略则使用源目录名。别名即 store 中的子目录名。
- `-m` / `--move`：移动目录而非复制（更快，但源目录会被移走）。

### 删除 `rm`

```powershell
jvms rm <别名> [-y]    # -y 跳过确认
```

### 体检与修复 `doctor`

```powershell
jvms doctor            # 只诊断，以 where java 作为终极验证
jvms doctor --fix      # 修复环境变量层面的配置漂移（需管理员）
```

`doctor` 只诊断不修复；发现环境偏离接管后的预期状态（如 `JAVA_HOME` 被改走、当前链接断链、PATH 条目被删）时给出提示。`--fix` 仅修复环境变量，不碰当前链接。

### 卸载 `uninstall`

```powershell
jvms uninstall [-y]
```

还原 `JAVA_HOME` 与 `PATH` 到接管前的原始快照，并删除 `C:\jdk` 链接。**仓库（store）保留**，需要时可重跑 `init` 再次接管。

## 目录约定

| 名称 | 路径 | 说明 |
| --- | --- | --- |
| 安装根目录 | 含 `jvms.exe` 的目录（默认 `C:\jvms\`） | 绿色便携，挪走整个目录即可迁移 |
| store | `安装根目录\store\`（可配置） | 所有 JDK 发行版的仓库，每个子目录名即一个别名；可用 `jvms config set store` 改到任意可写目录 |
| 当前链接 | `C:\jdk`（可配置） | 指向 store 中某发行版的 Junction，即 `JAVA_HOME`；可用 `jvms config set link` 改，但需重跑 `init` |
| 环境备份 | `安装根目录\backup-env-<时间戳>.json` | 接管前的原始快照，供卸载还原 |

## 从源码构建

需要 [Rust](https://www.rust-lang.org/) 工具链：

```powershell
cargo build --release
# 产物位于 target\release\jvms.exe
```

Release 配置已开启 `opt-level=z` + `lto` + `strip`，生成单文件、体积最小的便携可执行。
