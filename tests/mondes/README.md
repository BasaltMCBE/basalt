# Mondes du jeu pour les tests

`plat-1.16/db` : une petite base LevelDB écrite par Minecraft Bedrock lui-même (monde plat,
57 chunks, quatre moutons, format d'avant la 1.18 : biomes « Data2D », entités en liste par
chunk). Elle sert au test `reads_a_base_written_by_the_game` de `src/world/mojang.rs`.

Elle vient des tests de bedrock-provider (https://github.com/PrismarineJS/bedrock-provider,
dossier `test/mctestdb`), sous licence MIT :

    Copyright (c) PrismarineJS (licence MIT déclarée dans le package.json du projet)

    Permission is hereby granted, free of charge, to any person obtaining a copy of this
    software and associated documentation files (the "Software"), to deal in the Software
    without restriction, including without limitation the rights to use, copy, modify, merge,
    publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons
    to whom the Software is furnished to do so, subject to the following conditions:

    The above copyright notice and this permission notice shall be included in all copies or
    substantial portions of the Software.

    THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED,
    INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR
    PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE
    FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR
    OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
    DEALINGS IN THE SOFTWARE.

Pour essayer un monde à soi : `BASALT_MOJANG_WORLD=<dossier> cargo test --lib
reads_a_world -- --ignored --nocapture`.
