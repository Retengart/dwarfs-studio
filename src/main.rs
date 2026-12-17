mod locale;
mod operations;
mod state;
mod ui;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    ui::run()
}
