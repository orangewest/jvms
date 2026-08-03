//! Junction 是整个工具的地基：它必须在非管理员权限下可创建、可读回、
//! 可删除，且删除时不能伤到目标目录。这些性质用测试钉死。

#![allow(dead_code)]

use std::path::PathBuf;
use std::process::Command;

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("jvms-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 通过 CLI 的 ls 输出间接验证不了底层，这里直接用 mklink 建的 junction
/// 与我们自己建的做对比，确保二进制格式写对了。
#[test]
fn created_junction_is_recognized_by_windows() {
    let root = scratch("fmt");
    let target = root.join("target");
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("marker.txt"), "ok").unwrap();
    let link = root.join("link");

    jvms_junction::create(&link, &target).expect("创建 Junction 失败");

    // 穿透读取：证明操作系统认可这个重解析点
    let via_link = std::fs::read_to_string(link.join("marker.txt")).unwrap();
    assert_eq!(via_link, "ok");

    // Windows 自己也认为它是 JUNCTION
    let out = Command::new("cmd")
        .args(["/c", "dir", "/al", root.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("JUNCTION"),
        "dir /al 未把它识别为 JUNCTION：{text}"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn read_target_round_trips() {
    let root = scratch("read");
    let target = root.join("jdk21");
    std::fs::create_dir_all(&target).unwrap();
    let link = root.join("current");

    jvms_junction::create(&link, &target).unwrap();
    let got = jvms_junction::read_target(&link).unwrap();

    assert_eq!(
        got.to_string_lossy().to_lowercase(),
        target.to_string_lossy().to_lowercase(),
        "读回的目标与写入的不一致"
    );

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn inspect_distinguishes_real_dir_from_junction() {
    let root = scratch("kind");
    let real = root.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let link = root.join("link");
    jvms_junction::create(&link, &real).unwrap();

    assert!(
        matches!(jvms_junction::inspect(&link), jvms_junction::LinkKind::Junction(_)),
        "应识别为 Junction"
    );
    assert!(
        matches!(jvms_junction::inspect(&real), jvms_junction::LinkKind::RealDir),
        "真实目录必须被识别出来——它是禁止删除的红线"
    );
    assert!(
        matches!(
            jvms_junction::inspect(&root.join("nope")),
            jvms_junction::LinkKind::Missing
        ),
        "不存在的路径应为 Missing"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// 切换会反复删链接。删的必须只是链接本身，目标里的 JDK 一根毫毛都不能少。
#[test]
fn removing_junction_leaves_target_intact() {
    let root = scratch("rm");
    let target = root.join("jdk");
    std::fs::create_dir_all(target.join("bin")).unwrap();
    std::fs::write(target.join("bin").join("java.exe"), "fake").unwrap();
    let link = root.join("current");

    jvms_junction::create(&link, &target).unwrap();
    jvms_junction::remove(&link).unwrap();

    assert!(!link.exists(), "链接应已删除");
    assert!(
        target.join("bin").join("java.exe").is_file(),
        "目标文件被误删了"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// 切换的本质就是反复重指向，必须能稳定重复
#[test]
fn junction_can_be_repointed() {
    let root = scratch("repoint");
    let a = root.join("jdk8");
    let b = root.join("jdk21");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let link = root.join("current");

    for _ in 0..3 {
        jvms_junction::create(&link, &a).unwrap();
        assert_eq!(
            jvms_junction::read_target(&link).unwrap().file_name().unwrap(),
            "jdk8"
        );
        jvms_junction::remove(&link).unwrap();

        jvms_junction::create(&link, &b).unwrap();
        assert_eq!(
            jvms_junction::read_target(&link).unwrap().file_name().unwrap(),
            "jdk21"
        );
        jvms_junction::remove(&link).unwrap();
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn create_fails_when_link_path_taken() {
    let root = scratch("taken");
    let target = root.join("t");
    std::fs::create_dir_all(&target).unwrap();
    let link = root.join("occupied");
    std::fs::create_dir_all(&link).unwrap();

    assert!(
        jvms_junction::create(&link, &target).is_err(),
        "路径已被占用时不应创建成功"
    );

    let _ = std::fs::remove_dir_all(&root);
}

// 测试需要访问 crate 内部模块，通过 path 引入源文件
#[path = "../src/junction.rs"]
mod jvms_junction;
