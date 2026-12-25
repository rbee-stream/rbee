use clap::Parser;

#[tokio::main]
async fn main() {
    let args = queen_rbee::Args::parse();
    rbee_daemon::exit(queen_rbee::main(args, rbee_daemon::environment()).await)
}
