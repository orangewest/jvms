//! jvms —— Windows JDK 版本管理工具
//!
//! 设计要点：`JAVA_HOME` 与 `PATH` 在接管时一次性写死为 `C:\jdk`，
//! 之后切换版本只重建 `C:\jdk` 这个 Junction。Junction 普通用户即可创建，
//! 因此日常切换永远不需要管理员权限。详见 docs/adr/。

mod backup;
mod cmd;
mod console;
mod elevate;
mod env;
mod junction;
mod paths;
mod repl;
mod store;
mod util;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "jvms",
    version,
    about = "Windows JDK 版本管理工具——切换版本无需管理员权限",
    disable_help_subcommand = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// 接管环境：配置 JAVA_HOME 与 PATH（需要管理员，仅此一次）
    Init,

    /// 切换到指定版本
    #[command(visible_alias = "s")]
    Use {
        /// 别名，即 store 下的目录名
        alias: String,
    },

    /// 列出仓库中的所有 JDK
    #[command(visible_alias = "list")]
    Ls,

    /// 把一个已解压的 JDK 目录纳入仓库
    Add {
        /// JDK 根目录（其下应有 bin\java.exe）
        path: String,
        /// 别名，省略则使用源目录名
        alias: Option<String>,
        /// 移动而非复制
        #[arg(short = 'm', long = "move")]
        move_it: bool,
    },

    /// 从仓库删除一个 JDK
    Rm {
        alias: String,
        /// 跳过确认
        #[arg(short = 'y', long)]
        yes: bool,
    },

    /// 检查环境配置是否正常
    Doctor {
        /// 修复环境变量层面的问题（需要管理员）
        #[arg(long)]
        fix: bool,
    },

    /// 还原环境变量并移除当前链接（保留仓库）
    Uninstall {
        /// 跳过确认
        #[arg(short = 'y', long)]
        yes: bool,
    },
}

fn main() {
    console::init();

    // 提权子进程有独立控制台且会立即关闭，输出必须转录到日志由父进程回显
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == elevate::ELEVATED_FLAG) {
        args.remove(i);
        elevate::start_transcript();
    }

    // 命令行模式：带参数时直接解析并执行对应命令后退出进程。
    if !args.is_empty() {
        let cli = Cli::parse_from(
            std::iter::once("jvms".to_string()).chain(args.iter().cloned()),
        );
        std::process::exit(dispatch(cli.command, &args));
    }

    // 双击启动且无参数：进入交互控制台。
    repl::run();
}

/// 把解析后的命令分发到对应实现。命令行模式与交互控制台共用同一份逻辑。
///
/// `args` 为本次调用的原始分词（命令行模式是启动参数，交互模式是用户输入），
/// 提权命令会据此重新拉起自身。返回进程的退出码。
fn dispatch(command: Command, args: &[String]) -> i32 {
    match command {
        Command::Init => {
            // 不是管理员时由提权子进程完成，子进程结束后直接沿用其退出码，
            // 不再执行本进程的命令逻辑（命令行模式以此码退出，交互模式继续循环）。
            if let Some(c) = elevate::ensure(args) {
                return c;
            }
            cmd::init::run()
        }
        Command::Use { alias } => cmd::switch::run(&alias),
        Command::Ls => cmd::list::run(),
        Command::Add {
            path,
            alias,
            move_it,
        } => cmd::add::run(&path, alias.as_deref(), move_it),
        Command::Rm { alias, yes } => cmd::remove::run(&alias, yes),
        Command::Doctor { fix } => cmd::doctor::run(fix, args),
        // 提权在命令内部处理：确认对话必须在提权前完成
        Command::Uninstall { yes } => cmd::uninstall::run(yes, args),
    }
}
