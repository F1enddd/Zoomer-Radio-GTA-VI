# Сторонний код и лицензии

Мод построен на исходниках [GTA-VI-Spotify-Radio](https://github.com/c4k3ss/GTA-VI-Spotify-Radio), версии 0.3.4, автора c4k3ss, опубликованных по MIT License. Код адаптирован для воспроизведения пользовательских HTTP и локальных источников внутри игрового аудиодвижка. Лицензия MIT и уведомление об авторстве остаются в [LICENSE](LICENSE).

Исходная архитектура проекта опиралась на [Yandex Music Radio](https://github.com/decadencefromheaven/gta-vi-yandex-music-radio). Проект использовал отдельные компоненты PhoneKit и SDK VISE, которые в этом репозитории не распространяются.

Плеер аудио источников использует [Symphonia](https://github.com/pdeljanov/Symphonia) 0.5.5 по MPL-2.0. Для Rust crates и их уведомлений лаунчер и архив ручной установки содержат `LICENSES.txt`. Текст лицензии Symphonia хранится в `licenses/MPL-2.0.txt`.

В состав сборки также входят Rust crates, TOML сериализатор, библиотеки Windows bindings и HTTP клиент. Применимые лицензионные тексты перечислены в `LICENSES.txt`. Названия пакетов, версии и ссылки там сформированы из `Cargo.lock` при сборке.

Zoomer Radio не связан с Rockstar Games, Take-Two Interactive или авторами перечисленных проектов.
