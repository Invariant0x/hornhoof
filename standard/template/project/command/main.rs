// Запуск команды: разобрать аргументы, подключить срез, напечатать ответ.
#[path = "../../slices/shared/notes/logic/api.rs"]
mod notes;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help") {
        println!("{{slug}} add <текст> | list");
        return;
    }
    println!("{}", notes::run(&args));
}
