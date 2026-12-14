//! Builds WSJT-X's decoders and encoders into four small programs that the crate
//! embeds. They run as separate processes, so a fault in them cannot take the
//! station down. Needs gfortran (set `FC` to choose one); users of the built
//! application need nothing.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAMS: [&str; 4] = ["shackstack-jt9", "shackstack-wsprd", "shackstack-gen", "shackstack-msk144"];

fn run(command: &mut Command) {
    let out = command.output().unwrap_or_else(|e| {
        panic!("cannot run {:?}: {e}. Building WSJT-X modes needs gfortran (set FC).", command.get_program())
    });
    assert!(out.status.success(), "{command:?}\n{}", String::from_utf8_lossy(&out.stderr));
}

fn files(dir: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("vendored sources") {
        let path = entry.expect("readable").path();
        if path.is_dir() {
            files(&path, found);
        } else {
            found.push(path);
        }
    }
}

/// The word after `keyword` on lines that start with it, lower-cased.
fn named<'a>(source: &'a str, keyword: &'a str) -> impl Iterator<Item = String> + 'a {
    source.lines().filter_map(move |line| {
        let line = line.trim_start().to_ascii_lowercase();
        let rest = line.strip_prefix(keyword)?.strip_prefix([' ', ','])?;
        let rest = rest.split_once("::").map_or(rest, |(_, after)| after);
        let name: String =
            rest.trim_start().chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
        (!name.is_empty()).then_some(name)
    })
}

/// Fortran sources ordered so that every module is compiled before its users.
fn module_order(sources: &[PathBuf]) -> Vec<PathBuf> {
    let text: HashMap<&PathBuf, String> = sources
        .iter()
        .map(|p| (p, String::from_utf8_lossy(&std::fs::read(p).expect("readable")).into_owned()))
        .collect();
    let mut owner = HashMap::new();
    for path in sources {
        for name in named(&text[path], "module").filter(|n| n != "procedure") {
            owner.insert(name, path);
        }
    }
    fn visit<'a>(
        path: &'a PathBuf,
        text: &HashMap<&PathBuf, String>,
        owner: &HashMap<String, &'a PathBuf>,
        seen: &mut HashSet<&'a PathBuf>,
        order: &mut Vec<PathBuf>,
    ) {
        if seen.insert(path) {
            for dependency in named(&text[path], "use").filter_map(|n| owner.get(&n).copied()) {
                visit(dependency, text, owner, seen, order);
            }
            order.push(path.clone());
        }
    }
    let (mut seen, mut order) = (HashSet::new(), Vec::new());
    for path in sources {
        visit(path, &text, &owner, &mut seen, &mut order);
    }
    order
}

fn main() {
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    let objects = out.join("obj");
    std::fs::create_dir_all(&objects).expect("writable");
    let fc = std::env::var("FC").unwrap_or_else(|_| "gfortran".into());
    let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
    let cxx = std::env::var("CXX").unwrap_or_else(|_| "c++".into());
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let vendor = PathBuf::from("vendor/wsjtx");
    let lib = vendor.join("lib");
    let kiss = PathBuf::from("../ft8/vendor/ft8_lib");
    let includes: Vec<PathBuf> =
        ["", "77bit", "ft8", "ft4", "fst4", "qra/q65", "superfox", "superfox/qpc", "ftrsd", "wsprd"]
            .iter()
            .map(|d| lib.join(d))
            .chain([vendor.clone(), kiss.clone()])
            .collect();

    let compile = |source: &Path| -> PathBuf {
        let name = source.to_string_lossy().replace(['/', '\\', '.'], "_");
        let object = objects.join(format!("{name}.o"));
        let extension = source.extension().and_then(|e| e.to_str()).unwrap_or("");
        let mut command = match extension {
            "f90" => {
                let mut c = Command::new(&fc);
                c.args(["-ffree-line-length-none", "-fallow-argument-mismatch", "-fno-second-underscore"]);
                c.arg("-J").arg(&objects);
                c
            }
            "cpp" => Command::new(&cxx),
            _ => {
                let mut c = Command::new(&cc);
                c.arg("-std=gnu99");
                // The 72-bit Reed-Solomon codec used by JT65 is built for integer symbols.
                if source.parent().is_some_and(|p| p.ends_with("ftrsd")) && !source.ends_with("ftrsdap.c") {
                    c.arg("-DBIGSYM=1");
                    for f in ["init_rs", "encode_rs", "decode_rs", "free_rs"] {
                        c.arg(format!("-D{f}_char={f}_int"));
                    }
                }
                c
            }
        };
        command.args(["-O2", "-w"]);
        if os == "macos" {
            command.arg("-mmacosx-version-min=11.0");
        }
        for dir in &includes {
            command.arg("-I").arg(dir);
        }
        command.arg("-I").arg(&objects).arg("-c").arg(source).arg("-o").arg(&object);
        run(&mut command);
        object
    };

    let mut all = Vec::new();
    files(&lib, &mut all);
    all.sort();
    let has = |p: &Path, extension: &str| p.extension().is_some_and(|e| e == extension);
    let main_program = |p: &Path| p.ends_with("jt9.f90") || p.ends_with("jt9a.f90");
    let in_wsprd = |p: &Path| p.parent().is_some_and(|d| d.ends_with("wsprd"));

    // Files pulled in with `include` are not programs of their own.
    let included: HashSet<String> = all
        .iter()
        .flat_map(|p| {
            let text = String::from_utf8_lossy(&std::fs::read(p).expect("readable")).into_owned();
            text.lines()
                .filter_map(|line| {
                    let line = line.trim_start();
                    let rest = line.get(..7).filter(|w| w.eq_ignore_ascii_case("include"))?;
                    let name = line[rest.len()..].trim_start().strip_prefix(['\'', '"'])?;
                    name.split(['\'', '"']).next().map(str::to_ascii_lowercase)
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let is_included = |p: &Path| {
        p.file_name().is_some_and(|n| included.contains(&n.to_string_lossy().to_ascii_lowercase()))
    };
    let fortran: Vec<PathBuf> = all.iter().filter(|p| has(p, "f90") && !is_included(p)).cloned().collect();
    let (mut library, mut jt9, mut wsprd) = (Vec::new(), Vec::new(), Vec::new());
    let replaced = lib.join("jt9.f90");
    for source in module_order(&fortran) {
        // csrc/jt9.f90 stands in for the upstream file; see its header.
        let source = if source == replaced { PathBuf::from("csrc/jt9.f90") } else { source };
        let object = compile(&source);
        if main_program(&source) {
            jt9.push(object)
        } else {
            library.push(object)
        }
    }
    for source in all.iter().filter(|p| has(p, "c")) {
        let object = compile(source);
        // nhash.c is used by the library and wsprd alike.
        if (in_wsprd(source) && !source.ends_with("nhash.c")) || source.ends_with("init_random_seed.c") {
            wsprd.push(object)
        } else {
            library.push(object)
        }
    }
    for source in ["csrc/fftw_shim.c", "csrc/no_shmem.c", "csrc/crc.cpp"] {
        library.push(compile(Path::new(source)));
    }
    for source in ["fft/kiss_fft.c", "fft/kiss_fftr.c"] {
        library.push(compile(&kiss.join(source)));
    }
    let gen = vec![compile(Path::new("csrc/shackstack_gen.f90"))];
    let msk = vec![compile(Path::new("csrc/shackstack_msk144.f90"))];

    let archive = out.join("libshackstack_wsjtx.a");
    let _ = std::fs::remove_file(&archive);
    run(Command::new("ar").arg("rcs").arg(&archive).args(&library));

    // Older gfortran (before 13) has no such option and links it statically
    // along with libgfortran.
    let quadmath_flag = Command::new(&fc).arg("-dumpversion").output().is_ok_and(|o| {
        let version = String::from_utf8_lossy(&o.stdout);
        version.trim().split('.').next().and_then(|major| major.parse::<u32>().ok()).is_some_and(|v| v >= 13)
    });
    for (name, own) in PROGRAMS.iter().zip([jt9, wsprd, gen, msk]) {
        let program = out.join(name);
        let mut link = Command::new(&fc);
        link.args(&own).arg(&archive).arg("-o").arg(&program);
        // Nothing from the compiler's own libraries may be needed at run time.
        link.args(["-static-libgfortran", "-static-libgcc"]);
        if quadmath_flag {
            link.arg("-static-libquadmath");
        }
        match os.as_str() {
            // JT9 and Q65 put large arrays on the stack, as WSJT-X's own build allows for.
            "macos" => link.args([
                "-lc++",
                "-mmacosx-version-min=11.0",
                "-Wl,-dead_strip",
                "-Wl,-stack_size,0x4000000",
            ]),
            "windows" => link.args(["-static", "-lstdc++", "-Wl,--stack,67108864"]),
            _ => link.args(["-static-libstdc++", "-lstdc++", "-Wl,--gc-sections"]),
        };
        run(&mut link);
        // Windows' linker adds `.exe`; the crate embeds the programs by plain name.
        if os == "windows" {
            std::fs::rename(program.with_extension("exe"), &program).expect("the linked program");
        }
        if os == "macos" {
            run(Command::new("strip").arg("-x").arg(&program));
        }
    }

    for dir in ["vendor", "csrc"] {
        println!("cargo:rerun-if-changed={dir}");
    }
    println!("cargo:rerun-if-env-changed=FC");
}
