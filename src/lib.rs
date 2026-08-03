//! jvms —— Windows JDK 版本管理工具
//!
//! 设计要点：`JAVA_HOME` 与 `PATH` 在接管时一次性写死为配置的 link 目录，
//! 之后切换版本只重建该处的 Junction。Junction 普通用户即可创建，
//! 因此日常切换永远不需要管理员权限。详见 docs/adr/。

pub mod backup;
pub mod cmd;
pub mod config;
pub mod console;
pub mod elevate;
pub mod env;
pub mod junction;
pub mod paths;
pub mod repl;
pub mod store;
pub mod util;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "jvms",
    version,
    about = "Windows JDK 版本管理工具——切换版本无需管理员权限",
    disable_help_subcommand = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand)]
pub enum Command {
    /// 接管环境：配置 JAVA_HOME 与 PATH（需要管理员，仅此一次）
    Init {
        /// (内部) 由提权子进程使用，普通用户无需关心
        #[arg(long = "__store", hide = true)]
        store_in: Option<String>,
        /// (内部) 由提权子进程使用，普通用户无需关心
        #[arg(long = "__link", hide = true)]
        link_in: Option<String>,
    },

    /// 查看与修改配置（store / link 目录）
    Config {
        #[command(subcommand)]
        action: cmd::config::ConfigCmd,
    },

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

/// 把解析后的命令分发到对应实现。命令行模式与交互控制台共用同一份逻辑。
///
/// `args` 为本次调用的原始分词（命令行模式是启动参数，交互模式是用户输入），
/// 提权命令会据此重新拉起自身。返回进程的退出码。
pub fn dispatch(command: Command, args: &[String]) -> i32 {
    // 配置损坏属严重错误，任何命令启动前先校验并中止，绝不静默回退默认。
    config::preflight();

    match command {
        Command::Init { store_in, link_in } => {
            // init 内部自行处理提权（先把选择交给父进程交互，再拉起隐藏子进程），
            // 这里不再重复触发 elevate::ensure，避免丢失用户选定的 store/link。
            cmd::init::run(store_in, link_in)
        }
        Command::Config { action } => cmd::config::run(action),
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
