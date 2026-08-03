//! PATH 重建决定了接管时会从系统 PATH 里删掉哪些条目。
//! 误删会破坏用户环境，漏删会造成遮蔽（JAVA_HOME 已切换但 java -version 仍是旧版）。
//! 这里用本机真实的 PATH 形态做样本。

// 通过 path 引入源文件，其中未被测试用到的项会触发 dead_code 警告
#![allow(dead_code)]

#[path = "../src/paths.rs"]
mod paths;
#[path = "../src/env.rs"]
mod env;

/// 复刻 cmd::rebuild_path，避免为测试暴露内部模块
fn rebuild(raw: &str, prepend: &[String]) -> (Vec<String>, Vec<String>) {
    let mut removed = Vec::new();
    let mut kept: Vec<String> = prepend.to_vec();
    let mut tail = Vec::new();
    for e in env::split_path(raw) {
        if env::is_ours(&e) || env::is_java_entry(&e) {
            removed.push(e);
        } else {
            tail.push(e);
        }
    }
    kept.extend(tail);
    (kept, removed)
}

/// 与 cmd::prepend() 保持一致：当前 exe 目录下的 bin + 其 home 目录。
/// 这里直接用 paths::home_str()，保证与生产代码引用的是同一个来源。
fn prepend() -> Vec<String> {
    vec![paths::CURRENT_BIN.to_string(), paths::home_str()]
}

#[test]
fn removes_legacy_java_entries_from_real_world_path() {
    // 取自本机系统 PATH 的真实片段
    let raw = concat!(
        r"C:\Program Files (x86)\jdk/bin;",
        r"C:\Program Files\PowerShell\7;",
        r"C:\Windows\System32;",
        r"C:\Program Files\Go\bin;",
        r"C:\Program Files\gradle-8.7\bin;",
        r"C:\Program Files\jvms_v2.1.14_386;",
        r"C:\Program Files\nodejs\"
    );
    let (kept, removed) = rebuild(raw, &prepend());

    // 旧版用的是混合斜杠 `jdk/bin`，归一化必须能认出来
    assert!(
        removed.iter().any(|e| e.contains("(x86)\\jdk/bin")),
        "未移除旧的 jdk/bin 条目：{removed:?}"
    );
    assert!(
        removed.iter().any(|e| e.contains("jvms_v2.1.14_386")),
        "未移除旧版 jvms 条目：{removed:?}"
    );

    // 无关条目一个都不能少
    for keep in [
        r"C:\Windows\System32",
        r"C:\Program Files\Go\bin",
        r"C:\Program Files\gradle-8.7\bin",
        r"C:\Program Files\nodejs\",
        r"C:\Program Files\PowerShell\7",
    ] {
        assert!(kept.iter().any(|e| e == keep), "误删了无关条目 {keep}");
    }

    assert_eq!(kept[0], paths::CURRENT_BIN, "jdk\\bin 必须排在最前");
    assert_eq!(kept[1], paths::home_str(), "jvms 目录应紧随其后");
}

/// 只要我们的条目在最前，就不可能被遮蔽
#[test]
fn no_java_entry_survives_before_ours() {
    let raw = concat!(
        r"C:\Oracle\jdk-11\bin;",
        r"C:\Windows;",
        r"C:\Users\me\scoop\apps\temurin17\current\bin;",
        r"C:\tools\maven\bin"
    );
    let (kept, _) = rebuild(raw, &prepend());
    let ours = env::normalize(paths::CURRENT_BIN);
    let idx = kept.iter().position(|e| env::normalize(e) == ours).unwrap();
    assert!(
        !kept[..idx].iter().any(|e| env::is_java_entry(e)),
        "仍有 java 条目排在我们之前：{kept:?}"
    );
}

/// `javascript` 里含 "java" 子串，按整串匹配就会被误删
#[test]
fn does_not_misfire_on_javascript_like_names() {
    for benign in [
        r"C:\tools\javascript\bin",
        r"C:\Users\me\AppData\Roaming\npm",
        r"D:\javafoo-notjava\bin",
    ] {
        assert!(
            !env::is_java_entry(benign),
            "误判为 java 条目：{benign}"
        );
    }
}

#[test]
fn recognizes_java_flavors() {
    // 仅 JDK/JRE/GraalVM 这类"Java 发行版"算 java 条目。
    // 旧版 jvms 安装目录（含 jvms.exe）由 is_ours 负责清理，不属于此处范畴。
    for entry in [
        r"C:\Program Files\Java\jdk-17\bin",
        r"C:\jdk21\bin",
        r"C:\Program Files\jre1.8.0_301\bin",
        r"C:\graalvm-ce-java17\bin",
    ] {
        assert!(env::is_java_entry(entry), "未识别为 java 条目：{entry}");
    }
}

/// 我们自己的条目不算"待清理的 java 条目"，但重建时会先摘掉再置顶，
/// 保证重复执行不会累积重复项
#[test]
fn rebuild_is_idempotent() {
    let raw = format!(r"{};{};C:\Windows", paths::CURRENT_BIN, paths::home_str());
    let (once, _) = rebuild(&raw, &prepend());
    let (twice, _) = rebuild(&once.join(";"), &prepend());
    assert_eq!(once, twice, "重复执行产生了不同结果");
    assert_eq!(
        once.iter().filter(|e| *e == paths::CURRENT_BIN).count(),
        1,
        "条目重复累积了"
    );
}

#[test]
fn normalize_handles_mixed_separators_and_case() {
    assert_eq!(
        env::normalize(r"C:\Program Files (x86)\jdk/bin"),
        env::normalize(r"c:\program files (x86)\JDK\BIN\")
    );
}
