use std::process::Command;

#[test]
fn stub_subcommands_exit_nonzero() {
    let bin = env!("CARGO_BIN_EXE_goodnotion");
    for sub in ["init", "run", "status", "schedule", "doctor"] {
        let out = Command::new(bin).arg(sub).output().expect("run stub");
        assert!(!out.status.success(), "{sub} should exit non-zero");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("not implemented yet"),
            "{sub} stderr was: {stderr}"
        );
    }
}
