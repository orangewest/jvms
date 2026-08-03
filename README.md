# jvms

Windows 上的 JDK 版本管理工具 —— **切换版本永远不需要管理员权限**。

`jvms` 把 `JAVA_HOME` 和 `PATH` 在初始化时一次性指向固定路径 `C:\jdk`，此后切换 JDK 只是重建这个 `C:\jdk` 目录联接（Junction）。Junction 普通用户就能创建，所以日常切换、增删版本都不再弹 UAC。只有首次安装（`init`）这一步需要管理员权限。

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
  help                打印帮助
```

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
| store | `安装根目录\store\` | 所有 JDK 发行版的仓库，每个子目录名即一个别名 |
| 当前链接 | `C:\jdk` | 指向 store 中某发行版的 Junction，即 `JAVA_HOME` |
| 环境备份 | `安装根目录\backup-env-<时间戳>.json` | 接管前的原始快照，供卸载还原 |

## 从源码构建

需要 [Rust](https://www.rust-lang.org/) 工具链：

```powershell
cargo build --release
# 产物位于 target\release\jvms.exe
```

Release 配置已开启 `opt-level=z` + `lto` + `strip`，生成单文件、体积最小的便携可执行。
