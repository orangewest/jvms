//! 查看与修改配置（store / link 目录）。
//!
//! 配置写在安装根目录的 `jvms.json`。`store` 可随时改；`link` 已随 `init` 锁定，
//! 更换必须重跑 `init`。

use clap::{Subcommand, ValueEnum};

use crate::config;
use crate::console;

#[derive(Subcommand)]
pub enum ConfigCmd {
    /// 打印当前生效配置及每项来源（jvms.json / 默认）
    Show,
    /// 读取单项配置
    Get {
        key: KeyArg,
    },
    /// 设置单项配置（link 已初始化后拒绝）
    Set {
        key: KeyArg,
        value: String,
    },
    /// 重置为默认值（从文件中删除该项）
    Reset {
        key: KeyArg,
    },
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum KeyArg {
    Store,
    Link,
}

impl KeyArg {
    fn field(self) -> config::Field {
        match self {
            KeyArg::Store => config::Field::Store,
            KeyArg::Link => config::Field::Link,
        }
    }
}

pub fn run(cmd: ConfigCmd) -> i32 {
    match cmd {
        ConfigCmd::Show => {
            for (field, val, src) in config::describe() {
                console::emit(&format!("{} = {}   ({})", field.as_str(), val, src));
            }
            0
        }
        ConfigCmd::Get { key } => {
            let val = match key {
                KeyArg::Store => config::store_str(),
                KeyArg::Link => config::link_str(),
            };
            console::emit(&val);
            0
        }
        ConfigCmd::Set { key, value } => {
            let value = value.trim().to_string();
            match key {
                KeyArg::Store => {
                    if let Err(e) = config::validate_store(&value, &config::link_str()) {
                        console::fail(&format!("store 不合法：{e}"));
                        return 1;
                    }
                    if let Err(e) = config::set_store(&value) {
                        console::fail(&e);
                        return 1;
                    }
                    console::ok(&format!("store = {}", config::store_str()));
                    console::warn(
                        "修改 store 不会迁移已有 JDK；当前活动链接可能仍指向旧仓库，必要时重新 jvms use <别名>",
                    );
                    0
                }
                KeyArg::Link => {
                    if config::is_adopted() {
                        console::fail("link 已随 init 锁定，请重新执行 jvms init 来更换 link。");
                        return 1;
                    }
                    if let Err(e) = config::validate_link(&value, &config::store_str()) {
                        console::fail(&format!("link 不合法：{e}"));
                        return 1;
                    }
                    if let Err(e) = config::set_link(&value) {
                        console::fail(&e);
                        return 1;
                    }
                    console::ok(&format!("link = {}", config::link_str()));
                    0
                }
            }
        }
        ConfigCmd::Reset { key } => {
            if key == KeyArg::Link && config::is_adopted() {
                console::fail("link 已随 init 锁定，请重新执行 jvms init 来重置。");
                return 1;
            }
            if let Err(e) = config::reset(key.field()) {
                console::fail(&e);
                return 1;
            }
            console::ok(&format!("{} 已重置为默认", key.field().as_str()));
            0
        }
    }
}
