fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").unwrap() == "windows" {
        let mut res = winres::WindowsResource::new();
        res.set_icon("resources/app.ico");
        // File properties shown by Explorer and the task manager.  The numeric
        // version needs four parts; the package version has three.
        let version = env!("CARGO_PKG_VERSION");
        res.set("ProductName", "DeskPins");
        res.set("FileDescription", "DeskPins - pin any window on top");
        res.set("FileVersion", &format!("{version}.0"));
        res.set("ProductVersion", &format!("{version}.0"));
        res.set("OriginalFilename", "DeskPins.exe");
        res.set(
            "LegalCopyright",
            "Copyright (c) 2026 DeskPins Rust contributors",
        );
        res.set_language(0x0409);
        res.set_manifest(
            r#"
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
<dependency>
  <dependentAssembly>
    <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
  </dependentAssembly>
</dependency>
<compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
  <application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application>
</compatibility>
<application xmlns="urn:schemas-microsoft-com:asm.v3">
  <windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
  </windowsSettings>
</application>
</assembly>
"#,
        );
        res.compile().unwrap();
    }
}
