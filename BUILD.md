# Сборка

Установите Rust stable. Из корня проекта выполните `cargo test --locked` и `cargo build --release --locked`.

Библиотека собирается как Rust library, а не ASI. Для проверки иконок установите Python 3 и зависимости из requirements.txt, затем выполните `python -m unittest discover -s tests`.
