use clap::Parser;

#[tokio::main]
async fn main() {
    let args = queen_rbee::Args::parse();
    rbee_daemon::exit(queen_rbee::run(args, rbee_daemon::environment()).await)
}
