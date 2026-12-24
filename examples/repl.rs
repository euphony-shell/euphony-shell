use std::io::{self, Write};

fn main() {
    loop {
        print!("euphony> ");
        io::stdout().flush().expect("Failed to flush stdout");

        let mut input = String::new();
        let bytes_read = io::stdin()
            .read_line(&mut input)
            .expect("Failed to read line");

        if bytes_read == 0 {
            println!();
            break;
        }

        let line = input.trim();

        if line.is_empty() {
            continue;
        }

        if line == "exit" {
            break;
        }

        println!("type: {}", line);
    }
}
