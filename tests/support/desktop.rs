//! A LiveTest owns the process it starts. Clean up exactly that child even
//! when an assertion fails; never kill by executable name or by port.
use fission_test_driver::LiveTestClient;
use std::net::TcpListener;
use std::process::{Child, Command};

pub struct DesktopFixture {
    pub client: LiveTestClient,
    pub(crate) child: Child,
}

impl DesktopFixture {
    pub fn launch(command: &mut Command) -> anyhow::Result<Self> {
        let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
        let child = command
            .env("FISSION_TEST_CONTROL_PORT", port.to_string())
            .env("FISSION_BACKGROUND_TEST", "1")
            .spawn()?;
        let mut fixture = Self {
            client: LiveTestClient::connect(port),
            child,
        };
        fixture.client.wait_for_ready(20_000)?;
        anyhow::ensure!(
            fixture.child.try_wait()?.is_none(),
            "fixture exited during startup"
        );
        Ok(fixture)
    }

    pub fn finish(self) -> anyhow::Result<()> {
        self.client.quit()?;
        self.wait_for_exit()
    }

    pub fn wait_for_exit(mut self) -> anyhow::Result<()> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if let Some(status) = self.child.try_wait()? {
                anyhow::ensure!(status.success(), "fixture exited with {status}");
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        anyhow::bail!("fixture did not exit after the close request")
    }
}

impl Drop for DesktopFixture {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}
