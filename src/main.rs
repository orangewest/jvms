//! jvms 可执行入口。具体命令定义与分发见 lib 的 `Cli` / `dispatch`。

use clap::Parser;
use jvms::{console, elevate, paths, repl, Cli};

fn main() {
    console::init();

    // 提权子进程有独立控制台且会立即关闭，输出必须转录到日志由父进程回显
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == elevate::ELEVATED_FLAG) {
        args.remove(i);
        // 父进程通过 --__log 把日志路径直接传下来，避免 UAC 提权后环境变量
        // 变化导致子进程算出的路径与父进程读取的路径不一致。
        let mut log_path: Option<std::path::PathBuf> = None;
        if let Some(j) = args.iter().position(|a| a == elevate::LOG_FLAG) {
            args.remove(j);
            if j < args.len() {
                log_path = Some(std::path::PathBuf::from(args.remove(j)));
            }
        }
        elevate::start_transcript(log_path.unwrap_or_else(paths::elevation_log));
    }

    // 命令行模式：带参数时直接解析并执行对应命令后退出进程。
    if !args.is_empty() {
        match Cli::try_parse_from(std::iter::once("jvms".to_string()).chain(args.iter().cloned())) {
            Ok(cli) => std::process::exit(jvms::dispatch(cli.command, &args)),
            Err(e) => {
                // 解析失败也要写进转录日志，否则提权父进程只会看到空日志
                console::emit(&format!("参数解析失败：{e}"));
                std::process::exit(e.exit_code());
            }
        }
    }

    // 双击启动且无参数：进入交互控制台。
    repl::run();
}
