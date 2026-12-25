use clap::Parser;

#[tokio::main]
async fn main() {
    let args = rbee_hive::Args::parse();
    rbee_daemon::exit(rbee_hive::main(args, rbee_daemon::environment()).await)
}
