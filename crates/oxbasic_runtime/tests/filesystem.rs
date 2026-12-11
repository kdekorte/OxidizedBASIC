//! Filesystem statements and functions that operate without an open file.

use oxbasic_runtime::{run_source, Output};

struct Buf(String);

impl Output for Buf {
    fn write(&mut self, s: &str) {
        self.0.push_str(s);
    }
}

fn run(src: &str) -> Result<String, String> {
    let mut out = Buf(String::new());
    run_source(src, &mut out)?;
    Ok(out.0)
}

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("oxbasic-fs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn basic_path(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('"', "\"\"")
}

#[test]
fn filesystem_statements_metadata_dir_and_input_dollar_work() {
    let root = folder("all");
    let root = basic_path(&root);
    let src = format!(
        "ChDir \"{root}\"\n\
         MkDir \"work\"\n\
         ChDir \"work\"\n\
         Open \"alpha.txt\" For Output As #1\n\
         Print #1, \"abcdef\"\n\
         Close #1\n\
         Open \"alpha.txt\" For Input As #1\n\
         Print Input$(3, #1)\n\
         Print Input(99, #1)\n\
         Close #1\n\
         FileCopy \"alpha.txt\", \"beta.txt\"\n\
         Name \"beta.txt\" As \"gamma.txt\"\n\
         Print FileLen(\"gamma.txt\")\n\
         Print Year(FileDateTime(\"gamma.txt\")) >= 2020\n\
         Print CurDir <> \"\"\n\
         Print Dir(\"*.txt\")\n\
         Print Dir()\n\
         Kill \"*.txt\"\n\
         Print Dir(\"*.txt\")\n\
         Open \"one.tmp\" For Output As #1\n\
         Open \"two.tmp\" For Output As #2\n\
         Reset\n\
         Print FreeFile\n\
         Open \"raw.bin\" For Binary As #1\n\
         Dim n As Integer\n\
         n = 258\n\
         Put #1, , n\n\
         Print Seek(1)\n\
         Close #1\n\
         Kill \"*.tmp\"\n\
         Kill \"raw.bin\"\n\
         ChDir \"..\"\n\
         RmDir \"work\"\n",
    );
    let output = run(&src).unwrap();
    let words = output.split_whitespace().collect::<Vec<_>>();
    assert_eq!(
        words,
        [
            "abc",
            "def",
            "7",
            "True",
            "True",
            "alpha.txt",
            "gamma.txt",
            "1",
            "3"
        ]
    );
    assert!(!std::path::Path::new(&root).join("work").exists());
}

#[test]
fn missing_files_and_non_empty_directories_have_vb_errors() {
    let root = folder("errors");
    let root = basic_path(&root);
    let missing = run(&format!("ChDir \"{root}\"\nFileLen \"missing.txt\"\n")).unwrap_err();
    assert!(missing.contains("runtime error 53"), "{missing}");
    let non_empty = run(&format!(
        "ChDir \"{root}\"\nMkDir \"keep\"\nOpen \"keep/a.txt\" For Output As #1\nClose #1\nRmDir \"keep\"\n"
    ))
    .unwrap_err();
    assert!(non_empty.contains("runtime error 75"), "{non_empty}");
}
