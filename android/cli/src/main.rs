//! tkmcli —— 动态链接 libtkm2m4a.so 的命令行入口。
//! Android shell 无法直接调用 .so 中的函数，因此用这个薄封装供 sh 脚本使用。

use std::env;
use std::ffi::CString;
use std::os::raw::{c_char, c_double, c_int};
use std::process::exit;

#[link(name = "tkm2m4a")]
extern "C" {
    fn tkm_decrypt_file(input: *const c_char, output: *const c_char) -> c_int;
    fn tkm_meta(
        input: *const c_char,
        title: *mut c_char,
        title_cap: usize,
        artist: *mut c_char,
        artist_cap: usize,
        duration: *mut c_double,
    ) -> c_int;
    fn tkm_build_list_ex(
        dir: *const c_char,
        list_path: *const c_char,
        acc_count: *mut c_int,
        orig_count: *mut c_int,
    ) -> c_int;
    fn tkm_export_list(
        dir: *const c_char,
        list_path: *const c_char,
        out_dir: *const c_char,
    ) -> c_int;
    fn tkm_selftest() -> c_int;
}

fn cstr(value: &str) -> CString {
    CString::new(value).unwrap_or_else(|_| CString::new("").unwrap())
}

fn usage() {
    eprintln!(
        "用法:\n\
         tkmcli list <目录> <tkmList.txt>       扫描并生成 #伴奏/#原唱 分组列表\n\
         tkmcli export <目录> <列表> <输出目录> 按列表导出 .m4a\n\
         tkmcli convert <输入.tkm> <输出.m4a>   转换单个文件\n\
         tkmcli info <输入.tkm>                 查看歌名/歌手/时长\n\
         tkmcli selftest                        自检"
    );
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        usage();
        exit(2);
    }

    let code = match args[1].as_str() {
        "list" => {
            if args.len() < 4 {
                usage();
                2
            } else {
                let mut acc: c_int = 0;
                let mut orig: c_int = 0;
                let n = unsafe {
                    tkm_build_list_ex(
                        cstr(&args[2]).as_ptr(),
                        cstr(&args[3]).as_ptr(),
                        &mut acc,
                        &mut orig,
                    )
                };
                if n < 0 {
                    1
                } else {
                    println!(
                        "已写入 {}：共 {} 首（伴奏 {} / 原唱 {}）",
                        args[3], n, acc, orig
                    );
                    0
                }
            }
        }
        "export" => {
            if args.len() < 5 {
                usage();
                2
            } else {
                let n = unsafe {
                    tkm_export_list(
                        cstr(&args[2]).as_ptr(),
                        cstr(&args[3]).as_ptr(),
                        cstr(&args[4]).as_ptr(),
                    )
                };
                if n < 0 {
                    1
                } else {
                    println!("已导出 {} 个文件到 {}", n, args[4]);
                    0
                }
            }
        }
        "convert" => {
            if args.len() < 4 {
                usage();
                2
            } else {
                let rc = unsafe {
                    tkm_decrypt_file(cstr(&args[2]).as_ptr(), cstr(&args[3]).as_ptr())
                };
                if rc == 0 {
                    println!("已生成 {}", args[3]);
                }
                rc
            }
        }
        "info" => {
            if args.len() < 3 {
                usage();
                2
            } else {
                let mut title = [0 as c_char; 256];
                let mut artist = [0 as c_char; 256];
                let mut duration: c_double = 0.0;
                let rc = unsafe {
                    tkm_meta(
                        cstr(&args[2]).as_ptr(),
                        title.as_mut_ptr(),
                        title.len(),
                        artist.as_mut_ptr(),
                        artist.len(),
                        &mut duration,
                    )
                };
                if rc == 0 {
                    let t = unsafe {
                        std::ffi::CStr::from_ptr(title.as_ptr())
                            .to_string_lossy()
                            .into_owned()
                    };
                    let a = unsafe {
                        std::ffi::CStr::from_ptr(artist.as_ptr())
                            .to_string_lossy()
                            .into_owned()
                    };
                    println!("{} - {} | {:.2} 秒", a, t, duration);
                }
                rc
            }
        }
        "selftest" => {
            let rc = unsafe { tkm_selftest() };
            if rc == 0 {
                println!("selftest OK");
            } else {
                eprintln!("selftest FAILED");
            }
            rc
        }
        _ => {
            usage();
            2
        }
    };
    exit(code);
}
