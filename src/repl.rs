//! 交互控制台。双击 exe（无参数启动）时进入：读入命令循环执行，直到 exit/quit。
//!
//! 所有命令都复用与命令行模式完全相同的分发逻辑（`crate::dispatch`），
//! 因此交互模式与命令行模式的行为一致，不存在第二套实现。

use std::io::{self, BufRead, Write};

use clap::Parser;

use crate::console::{self, BOLD, CYAN, DIM, GREEN, RESET};
use crate::{dispatch, Cli};

/// 进入交互循环。仅在没有任何命令行参数时被 `main` 调用，正常不会返回直到退出。
pub fn run() {
    banner();

    let stdin = io::stdin();
    loop {
        print!("{CYAN}jvms>{RESET} ");
        io::stdout().flush().ok();

        let mut line = String::new();
        match stdin.lock().read_line(&mut line) {
            // Ctrl+Z / EOF / 读取失败：自然退出控制台
            Ok(0) | Err(_) => {
                console::emit("");
                break;
            }
            Ok(_) => {}
        }

        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        // 控制台内建指令：在交给 clap 之前先拦截
        match crate::util::shell_split(line).as_slice() {
            [] => continue,
            [head, ..] => match head.as_str() {
                "exit" | "quit" | "q" => {
                    console::info("再见。");
                    break;
                }
                "help" | "?" => {
                    help();
                    continue;
                }
                "clear" | "cls" => {
                    // ANSI 转义清屏，绝大多数 Windows 终端支持
                    print!("\x1b[2J\x1b[3J\x1b[H");
                    io::stdout().flush().ok();
                    continue;
                }
                _ => {}
            },
        }

        let tokens = crate::util::shell_split(line);
        let cli = match Cli::try_parse_from(
            std::iter::once("jvms".to_string()).chain(tokens.iter().cloned()),
        ) {
            Ok(c) => c,
            Err(e) => {
                // --help / 解析失败都会落到这里，直接把 clap 的报错打出来
                let _ = e.print();
                continue;
            }
        };

        // 退出码在交互模式下忽略：控制台继续等待下一条命令
        dispatch(cli.command, &tokens);
    }
}

fn banner() {
    console::emit(&format!(
        "{BOLD}jvms 交互控制台{RESET}  {DIM}v{}{RESET}",
        env!("CARGO_PKG_VERSION")
    ));
    console::info("键入命令后回车执行；输入 help 查看全部命令，exit 退出。");
    console::emit("");
}

fn help() {
    console::emit(&format!("{BOLD}可用命令{RESET}"));
    let rows = [
        ("use <别名>", "切换到指定版本（别名即 store 下的目录名）"),
        ("ls", "列出仓库中的所有 JDK"),
        ("add <路径> [别名]", "把一个已解压的 JDK 目录纳入仓库"),
        ("rm <别名>", "从仓库删除一个 JDK"),
        ("doctor [--fix]", "检查环境配置；--fix 修复环境变量问题"),
        ("init", "接管环境（需管理员，仅此一次）"),
        ("uninstall", "还原环境变量并移除当前链接"),
        ("help", "显示本帮助"),
        ("clear", "清屏"),
        ("exit / quit", "退出控制台"),
    ];
    for (cmd, desc) in rows {
        console::emit(&format!("  {GREEN}{:<18}{RESET}{DIM}{desc}{RESET}", cmd));
    }
}
