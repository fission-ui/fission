use fission_test_driver::LiveTestClient;
use std::net::TcpListener;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

// Even a failed assertion should leave no calculator running.
struct Window(Child);

impl Drop for Window {
    fn drop(&mut self) {
        if matches!(self.0.try_wait(), Ok(None)) {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

#[test]
#[ignore = "opens a desktop window; run with cargo test --test window -- --ignored"]
fn the_running_calculator_reprices_an_extra_screen() -> anyhow::Result<()> {
    let port = TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port();
    let mut window = Window(
        Command::new(env!("CARGO_BIN_EXE_estimate"))
            .env("FISSION_TEST_CONTROL_PORT", port.to_string())
            .env("FISSION_BACKGROUND_TEST", "1")
            .spawn()?,
    );
    let client = LiveTestClient::connect(port);
    client.wait_for_ready(20_000)?;
    anyhow::ensure!(window.0.try_wait()?.is_none(), "app exited at startup");
    client.wait_for_text("£1,020", 5_000)?;
    client.screenshot("estimate-before.png")?;
    client.tap_semantic_identifier("add-screen")?;
    client.wait_for_text("£1,100", 5_000)?;
    client.assert_text_visible("Pages at £45 each: 4")?;
    client.assert_text_visible("Screens at £80 each: 4")?;
    client.screenshot("estimate-after.png")?;
    client.quit()?;

    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(status) = window.0.try_wait()? {
            anyhow::ensure!(status.success(), "app exited with {status}");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    anyhow::bail!("window did not close")
}
