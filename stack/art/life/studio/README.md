# Подготовка игровых моделей экипажа

Шесть готовых ресурсов лежат рядом с `crew.ts` (`src/slices/directions/ship/life/ui/web`). Для обычной сборки игры достаточно этих файлов. Сценарии в `studio` нужны художнику при изменениях моделей. Они запускаются офлайн из `src/slices/directions/ship/life/ui/web` (рабочий каталог) и записывают новые версии в этот каталог.

## Источники и лицензии

Для геометрии и анимации использованы [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/) и бесплатные выпуски Standard. Ниже перечислено содержимое игровых ресурсов.

| Источник | Использование | Результат |
| --- | --- | --- |
| [Blender Studio и участники сообщества, Human Base Meshes v1.4.1](https://www.blender.org/download/demo-files/#assets), [архив](https://mirror.blender.org/demo/asset-bundles/human-base-meshes/human-base-meshes-bundle-v1.4.1.zip) | По одной взрослой женской и мужской голове Realistic. Обрезаны у шеи. Для каждой вершины запечено затенение по 32 лучам. Лицензия CC0 указана в тексте Human Base Meshes внутри файла. | `portraits.json` |
| [Quaternius, Universal Base Characters](https://quaternius.com/packs/universalbasecharacters.html), файл License_Standard.txt | Два рига Superhero, исходные веса скелета, геометрия прилегающей одежды и кистей. Выровнены плечи и запястья, подогнаны проймы, талия, бёдра и горловина. Из Hair_Beard получена маска роста волос на поверхности лица. | `suits.json`, `hair.json` |
| [Quaternius, Modular Character Outfits — Fantasy](https://quaternius.itch.io/modular-character-outfits-fantasy), файл License_Standard.txt | Две пары Peasant_Feet со своими весами. Обувь подогнана к голени и точкам контакта с полом. | `suits.json` |
| [Quaternius, Universal Animation Library](https://quaternius.com/packs/universalanimationlibrary.html) и [вторая библиотека](https://quaternius.com/packs/universalanimationlibrary2.html), файлы License.txt | Из двух библиотек взяты 15 клипов. Blender вычисляет ориентации 52 костей в позе покоя. Подготовленные ключи задают движения рук и пальцев. Игра решает опору ног, траектории тела, ограничения локтей и запястий и контакты с предметами. | `motions.json` |
| [MakeHuman System Assets, редакция CC0](https://download.makehumancommunity.org/assets/assetpacks/makehuman_system_assets.html) и [базовая топология](https://github.com/makehumancommunity/makehuman/blob/master/makehuman/data/3dobjs/base.obj), Data Collection AB, Joel Palmius и Jonas Hauquier | Семь причёсок, форма и прозрачность бровей и ресниц, текстура радужки. На лицевую часть базовой головы перенесены оттенки четырёх вариантов кожи. Сохранены только фрагменты лица. | `styles.json` |
| [Poly Haven, Denim Fabric 02](https://polyhaven.com/a/denmin_fabric_02), [лицензия CC0](https://polyhaven.com/license) | Яркость нитей, вариации шероховатости и два канала карты нормалей для рабочей формы и брюк. | `styles.json` |
| Четыре оригинальных листа вымышленных портретов проекта | На двух эталонных головах запечена карта локальных оттенков, веснушек, деталей кожи и возрастных черт. Подвижная область глаз и губ исключена. Семь измерений на каждый портрет управляют пропорциями век, бровей и губ. Лицензия на исходные листы остаётся у проекта. | `tones.json` |

Оригинальные пакеты, исходные тела, инструменты анализа и промежуточные координаты портретов остаются в отдельном каталоге подготовки. Клиент получает только одетых персонажей. Выбор внешности принадлежит составу экипажа. Роли и имена не задают гендер модели.

## Подготовка геометрии и движений

Проверено в Blender 5.2.2 LTS с заводскими настройками. Переменная `BLENDER` содержит полный путь к исполняемому файлу. `HEADS` указывает на распакованный `human_base_meshes_bundle.blend`. `RIGS` указывает на отдельный каталог со следующими файлами. Сохраняйте оригинальные имена glTF и соседних BIN и PNG при копировании.

- Из Base Characters/Godot - UE возьмите Superhero_Female_FullBody и Superhero_Male_FullBody.
- Из Hairstyles/Rigged to Head Bone/glTF (Godot -Unreal) возьмите Hair_Beard.
- В актуальном Exports/glTF (Godot-Unreal)/Modular Parts возьмите Female_Peasant_Feet и Male_Peasant_Feet.
- Из Unreal-Godot каждой библиотеки возьмите UAL1_Standard.glb и UAL2_Standard.glb.

```sh
"$BLENDER" -b -t 3 --factory-startup --disable-autoexec --python-exit-code 1 --python studio/retarget.py -- "$RIGS"
"$BLENDER" -b -t 3 --factory-startup --disable-autoexec --python-exit-code 1 --python studio/suits.py -- "$RIGS"
"$BLENDER" -b -t 3 --factory-startup --disable-autoexec "$HEADS" --python-exit-code 1 --python studio/portrait.py
"$BLENDER" -b -t 3 --factory-startup --disable-autoexec --python-exit-code 1 --python studio/hair.py -- "$RIGS"
```

Используются две походки, стойка, беседа, посадка и подъём, две позы на стуле, ремонт, управление, захват, питьё, скрещивание рук, полив и подъём с койки. В `studio/retarget.py` указан полный список исходных имён. Для бесшовного движения между ключами `rig.ts` интерполирует кватернионы. Локальные единицы равны метрам. Ось +X смотрит вперёд, +Y вверх, +Z вправо. Высота палубы и размещение обстановки задаются кораблём.

## Офлайн-подготовка карты оттенков

В папке `TOOLS` разместите распакованный каталог `package` из [@mediapipe/tasks-vision 0.10.22-rc.20250304](https://registry.npmjs.org/@mediapipe/tasks-vision/-/tasks-vision-0.10.22-rc.20250304.tgz) и [face_landmarker.task, float16, выпуск 1](https://storage.googleapis.com/mediapipe-models/face_landmarker/face_landmarker/float16/1/face_landmarker.task). Код [MediaPipe](https://github.com/google-ai-edge/mediapipe/blob/master/LICENSE) распространяется по Apache-2.0. Сама модель используется только как [инструмент определения ориентиров](https://ai.google.dev/edge/mediapipe/solutions/vision/face_landmarker/web_js). Инструмент, его модель и Playwright в приложение не включены.

Переменная `PLAYWRIGHT` указывает на полный путь к каталогу отдельной установки Playwright с Chromium. В `ART` нужны оригинальные листы crew-0.png, crew-1.png, crew-2.png и crew-3.png в одобренной редакции. `studio/tones.mjs` проверяет их SHA-256 и контрольную сумму модели перед обработкой. Произвольные пользовательские фотографии не принимаются. Встроенная калибровка `studio/heads.json` описывает две исходные игровые головы в анфас, по 478 пар координат в ортографической проекции с полем 338 мм и центром на 12 мм ниже уровня глаз. Расчёт ведётся в изолированной вкладке, все запросы обрабатываются из указанных файлов. Внешние соединения и загрузки блокируются.

```sh
node --input-type=module - <<'NODE'
import {createRequire} from "node:module";
import {resolve} from "node:path";
import {writeFileSync} from "node:fs";
const {chromium}=createRequire(import.meta.url)(process.env.PLAYWRIGHT);
const browser=await chromium.launch({headless:true});
try {
  const page=await browser.newPage({serviceWorkers:"block"});
  const files=new Map([
    ["/tones.mjs",resolve("studio/tones.mjs")],
    ["/heads.json",resolve("studio/heads.json")],
  ]);
  for(let i=0;i<4;i++) files.set("/sheet"+i+".png", resolve(process.env.ART,"crew-"+i+".png"));
  const wasm=["","_nosimd"].flatMap(id=>["js","wasm"].map(ext=>"package/wasm/vision_wasm"+id+"_internal."+ext));
  for(const file of ["package/vision_bundle.mjs","face_landmarker.task",...wasm])
    files.set("/"+file,resolve(process.env.TOOLS,file));
  await page.route("**/*",route=>{
    const url=new URL(route.request().url());
    if(url.origin!=="https://offline.invalid"||route.request().method()!=="GET")return route.abort();
    if(url.pathname==="/")return route.fulfill({contentType:"text/html",body:"<body></body>"});
    return files.has(url.pathname)?route.fulfill({path:files.get(url.pathname)}):route.abort();
  });
  await page.goto("https://offline.invalid/");
  const output=await page.evaluate(async()=>{
    const {FaceLandmarker,FilesetResolver}=await import("/package/vision_bundle.mjs");
    const {bakeCatalogue}=await import("/tones.mjs");
    const bytes=file=>fetch(file).then(r=>r.arrayBuffer());
    return bakeCatalogue({
      FaceLandmarker, FilesetResolver,
      wasm:"/package/wasm", model:await bytes("/face_landmarker.task"),
      heads:await fetch("/heads.json").then(r=>r.json()),
      images:await Promise.all([0,1,2,3].map(i=>bytes("/sheet"+i+".png")))
    });
  });
  writeFileSync("tones.json",JSON.stringify(output)+"\n");
} finally {
  await browser.close();
}
NODE
```

## Карты волос, лица и формы

Использован официальный [архив MakeHuman с пометкой CC0](https://files.makehumancommunity.org/asset_packs/makehuman_system_assets/makehuman_system_assets_cc0.zip). Его SHA-256 равен `b542127a8e25547c7c29c19f2d1d2adb9a664c80396ecd694095dbc8028a0107`. [Условия MakeHuman для игровых ресурсов](https://static.makehumancommunity.org/about/license.html) применяются к графическим данным. Подготовка написана отдельно для этого среза.

Переменная `CATALOGUE` указывает на временный каталог художника. Поместите в него [base.obj](https://raw.githubusercontent.com/makehumancommunity/makehuman/master/makehuman/data/3dobjs/base.obj), в подкаталог `system` распакуйте папки `hair`, `eyelashes`, `eyebrows`, `skins` и `eyes`. В корень каталога положите три JPG из [Denim Fabric 02, 1K](https://polyhaven.com/a/denmin_fabric_02) с исходными именами `denmin_fabric_02_diff_1k.jpg`, `denmin_fabric_02_nor_gl_1k.jpg` и `denmin_fabric_02_rough_1k.jpg`. Подготовка проверяет контрольные суммы топологии и ткани, а также пометку CC0 в заголовках всех задействованных OBJ, MHCLO и MHMAT.

Исходные карты отрисовываются один раз во временной изолированной вкладке. В игре каждая модель загружает нужные ей пряди. Персональные оттенки, выбор причёски и отдельные детали хранятся по номеру портрета. Текстуры и скелетная анимация работают без дополнительных веб-сервисов.

```sh
node --input-type=module - <<'NODE'
import {createRequire} from "node:module";
import {resolve} from "node:path";
import {writeFileSync} from "node:fs";
import {prepare,shadeMaps} from "./studio/styles.mjs";
const {chromium}=createRequire(import.meta.url)(process.env.PLAYWRIGHT);
const {cards,triangles,files}=prepare(process.env.CATALOGUE);
const browser=await chromium.launch({headless:true,args:["--use-gl=angle","--use-angle=metal"]});
try{
 const page=await browser.newPage({serviceWorkers:"block"});
 page.on('console',msg=>console.log(msg.text().slice(0,90)));
 await page.route("**/*",route=>{
    const url=new URL(route.request().url());
    if(url.origin!=="https://studio.invalid"||route.request().method()!=="GET")return route.abort();
    if(url.pathname==="/")return route.fulfill({contentType:"text/html",body:"<body></body>"});
    const key=/^\/asset-(\d+)$/.exec(url.pathname);
    return key&&files[Number(key[1])]?route.fulfill({path:resolve(files[Number(key[1])])}):route.abort();
 });
 await page.goto("https://studio.invalid/");
 const images=await page.evaluate(shadeMaps,triangles);
 for(const [name,data] of Object.entries(images)){
  console.log(name,data.length)
 }
 const result=JSON.stringify({cards,...images})+"\n";
 console.log("combined size",result.length);
 writeFileSync(process.env.STYLES||'styles.json',result);
}finally{await browser.close()}
NODE
```

## Мебель и карта пола

В `bake-floor.mjs` альфа-канал атрибута COLOR_0 исходной сцены хранит номер предмета. Код 255 относится к неподвижным поверхностям. Для кодов 1–63 запекаются отдельные участки с шагом 5 см в `footprints.json`. Карта `floor.json` содержит постоянные препятствия и свободные интервалы с шагом 10 см. Обе карты учитывают горизонтальный запас 18,8 см вокруг предметов для прохода человека.

При сборке комнаты `Layout.furniture` содержит только изменённые записи `FurnitureMove`. Опорная точка, подходы, места, стороны стола и его маска сначала поворачиваются вокруг `source.pivot` на указанное число четвертей оборота и переносятся в `x, y` целевой комнаты. Далее применяется стыковочный поворот этой комнаты. В плоскости Three одна четверть переводит `(x, z)` в `(z, −x)`. В стоящей на хранении группе освобождаются препятствия и все резервируемые места. При включении модуля 12 элементы с кодом видимости 140 пропускаются.

## Контроль сборки

Повторное запекание `styles.json` проверяется командой `cmp` на копии результата. Другие версии Blender и кодировщика WebP могут давать отличия на уровне округления. Сравнить контрольные суммы исходников можно командой `shasum -a 256`.

| Файл | SHA-256 |
| --- | --- |
| human_base_meshes_bundle.blend | `3c121505651140ceb4d69fd1d8923f7788ffadd81672f5be14845a5f2c75c137` |
| Universal Base Characters Standard, ZIP | `fdbf1804c90dfc1ea03e992bff7da2dfd1a79318e13270a660180f9308455f40` |
| Modular Character Outfits — Fantasy Standard, ZIP | `d7d1196601ddeadedfb7288f8e5624c35ad1a7287fc68de97c223b6e8ce2b926` |
| UAL1_Standard.glb | `69591853d817488edaa8fd9bf8fc1d821eaeaf789f8627b3cd23b41c4ed67997` |
| UAL2_Standard.glb | `8cee20ab1bc55130092447e810e26df22dd2803eccc54f52137a7d54d7ab88a8` |
| @mediapipe/tasks-vision, TGZ | `22394f64b4ad92d1e97a586ea08002d73735a390b726af40beac9bb3b0cc6563` |

После изменения интерьера маски пола пересобирают командой `node bake-floor.mjs "$PLAN" "$CORE" "$WING"`. Нужны план корабля в JSON и две несжатые исходные сцены GLB.

Из корня проекта запустите `npm run check -- directions/ship/life` и `node_modules/.bin/oxlint --deny-warnings src/slices/directions/ship/life`. Контакты с телом проверяются по выборке вершин на промежуточных кадрах. На игровом освещении проверьте также крупные планы спереди и с затылка, посадку, шаги, хват ложки и появление пледа.

