fn main() -> anyhow::Result<()> {
    fission::server::run_from_cli(storefront_islands::storefront_server())
}
