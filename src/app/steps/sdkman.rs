use crate::app::App;
use crate::config::home_dir;

impl App {
    pub(crate) fn sdk(&mut self) {
        let home = match home_dir() {
            Ok(h) => h,
            Err(e) => {
                self.runner.skip("sdk", e);
                return;
            }
        };
        let init = home.join(".sdkman/bin/sdkman-init.sh");
        if !init.is_file() {
            self.runner.skip("sdk", "SDKMAN not installed");
            return;
        }
        for args in [
            "selfupdate",
            "update",
            "upgrade",
            "install kotlintoolchain",
            "upgrade kotlintoolchain",
        ] {
            let script = format!(
                "source '{}' && yes 2>/dev/null | sdk {args}",
                init.display()
            );
            self.runner
                .command(format!("sdk {args}"), "bash", ["-c", &script]);
        }
        self.simple_if(
            "kotlin",
            "kotlin toolchain warm-up",
            "kotlin",
            &["--version"],
            "kotlin not on PATH",
            true,
        );
    }
}
