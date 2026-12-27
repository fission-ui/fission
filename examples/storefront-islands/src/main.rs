fn main() -> anyhow::Result<()> {
    #[cfg(feature = "browser-qa")]
    let app = storefront_islands::qualification::server();
    #[cfg(not(feature = "browser-qa"))]
    let app = storefront_islands::storefront_server();
    fission::server::run_from_cli(app)
}
