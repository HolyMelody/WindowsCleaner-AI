fn main() {
    slint_build::compile("ui/app.slint").unwrap();

    // 程序图标与版本资源：让资源管理器、任务栏、属性页都认得这个程序。
    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("resources/omnisweep.ico");
        res.set("ProductName", "OmniSweep");
        res.set("FileDescription", "OmniSweep 磁盘清理");
        res.set("LegalCopyright", "CC BY-NC-SA 4.0");
        res.set("OriginalFilename", "omnisweep-native.exe");
        if let Err(e) = res.compile() {
            println!("cargo:warning=图标资源嵌入失败: {e}");
        }
    }
}