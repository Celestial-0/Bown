use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
};

const FILES: [&str; 2] = ["candidate.zip", "inventory.json"];

fn main() {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let prepared = PathBuf::from(env::var_os("PREPARED_RUN").unwrap());
    let forward = || {
        Command::new(env::var_os("REAL_BOWN").unwrap())
            .args(&args)
            .status()
            .unwrap()
            .code()
            .unwrap()
    };
    if args[0] == "package" {
        assert_eq!(
            fs::read(&args[2]).unwrap(),
            fs::read(prepared.join("Input/bown-release.toml")).unwrap()
        );
        let dir = Path::new(&args[4]);
        let source = prepared.join(dir.file_name().unwrap());
        fs::create_dir(dir).unwrap();
        for file in FILES {
            fs::copy(source.join(file), dir.join(file)).unwrap();
        }
        return;
    }
    if args[0] != "verify" {
        process::exit(forward());
    }
    let inventory = Path::new(&args[2]);
    let dir = inventory.parent().unwrap();
    let (branch, diagnostic) = match dir.file_name().unwrap().to_str().unwrap() {
        name @ ("Candidate" | "Repeat") => {
            // The CLI's earlier verification applies only to byte-identical copies.
            for file in FILES {
                assert!(
                    fs::read(dir.join(file)).unwrap()
                        == fs::read(prepared.join(name).join(file)).unwrap()
                );
            }
            return;
        }
        "Tampered" => (
            "tampered",
            "release archive SHA-256 does not match its inventory",
        ),
        "Rejected legacy inventory"
            if fs::read_to_string(inventory)
                .unwrap()
                .contains("hull_version") =>
        {
            ("legacy", "unknown field `hull_version`")
        }
        "Rejected legacy inventory" => ("legacy-control", "control must succeed"),
        _ => process::exit(forward()),
    };
    if branch != env::var("BRANCH").unwrap() {
        process::exit(forward());
    }
    let archive = dir.join("candidate.zip");
    let fault = env::var("FAULT").unwrap();
    fs::write("injected", &fault).unwrap();
    match fault.as_str() {
        "unrelated" => eprintln!("unrelated archive open failure (os error 5)"),
        "wrong" => eprintln!("unknown field `different_field`; payload SHA-256 mismatch"),
        "stdout" => println!("{diagnostic}"),
        "empty" => (),
        "case" => eprintln!("{}", diagnostic.to_uppercase()),
        "missing" => {
            fs::remove_file(archive).unwrap();
            process::exit(forward());
        }
        "changed" => {
            let mut bytes = fs::read(&archive).unwrap();
            *bytes.last_mut().unwrap() ^= 1;
            fs::write(archive, bytes).unwrap();
            process::exit(forward());
        }
        "accept" => {
            let original = fs::read(inventory).unwrap();
            fs::copy(
                dir.parent().unwrap().join("Candidate/inventory.json"),
                inventory,
            )
            .unwrap();
            let code = forward();
            fs::write(inventory, original).unwrap();
            process::exit(code);
        }
        code @ ("0" | "1" | "7" | "101") => {
            eprintln!("{diagnostic}");
            process::exit(code.parse().unwrap());
        }
        other => panic!("unknown candidate test fault: {other}"),
    }
    process::exit(2);
}
