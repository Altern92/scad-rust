# scad-rust ir OpenSCAD CAD skill benchmarkas

Vietinių kelių prefiksai ir paskyrų duomenys anonimizuoti. Išsaugoti originalūs matavimai ir verdiktai.

Matavimai atlikti 2026-12-03 tame pačiame Windows kompiuteryje naudojant vienodus STL failus. Rust vykdomasis failas veikė natyviai. WSL naudota tik jam sukompiliuoti.

- Įdiegtas skill pažymėtas `84c2bd5`. Matmenų, skylių, praeinamumo ir judesio checker implementation bytes sutampa su tos Git versijos failais. Viso pipeline ir dinamikos bandymams naudojami faktiškai įdiegti vietiniai skriptai.
- Antras etalonas – izoliuota `3fa5f1f` kopija su ta pačia Windows legacy runtime.
- Rust – vietinis kodas ant `161259c` su judesio, gylio ir brėžinių pataisomis. Dvejetainio SHA‑256 `74be69a46bfcda770650ed1aed564ce36a457b628832d5fade1ba42e2f8c1780`. Šaltinio pakeitimų archyvo SHA‑256 `2caa7c81213c7851fbf0c9187cf667452ab73423d1de642559c29ecd5fbfa6e0`.
- OpenSCAD `2026.06.04` su Manifold, the recorded Rust mesh-engine build and geometry backend versions.
- Atskiros patikros matuotos nuo proceso paleidimo iki išėjimo, penkiais poriniais kartojimais kiekvienai įvesčiai, kaitaliojant vykdymo eilę. Laikas apima įrankių grandinės ir bibliotekų paleidimą.

## Įdiegto skill atskiros patikros

| Kontrolinė įvestis | Įdiegtas skill, mediana | Rust, mediana | Laiko santykis |
|---|---:|---:|---:|
| Išoriniai matmenys | 3,997 s | 0,158 s | 25,3× |
| Skylės skersmuo | 4,424 s | 0,211 s | 21,0× |
| Angos praeinamumas | 3,800 s | 0,143 s | 26,6× |
| Judesys be susidūrimo | 3,395 s | 0,195 s | 17,4× |

Rust teisingai įvertino 8 iš 8 skirtingų kontrolinių atvejų. Įdiegtas skill teisingai įvertino 7 iš 8. Su `teeth: 4` jis grąžino PASS judesio atveju, kuriame ties 180° rotoriaus iškyša persidengia su statine kliūtimi. Rust aptiko susidūrimą. Abi realizacijos išmatavo išorinius matmenis `[20,000; 20,000; 8,000]` mm ir skylę `9,995 mm` tarp plokštumų. Analitinis 96 kampų Ø10 mm daugiakampio matmuo tarp plokštumų yra 9,994646 mm. [Neapdoroti rezultatai](installed-checkers.json)

## Naujesnis skill etalonas

`3fa5f1f` ir Rust teisingai įvertino visus 8 kontrolinius atvejus. Matmenų, skylės skersmens, praeinamumo ir švaraus judesio medianų santykiai atitinkamai buvo 20,9×, 17,4×, 20,1× ir 14,7×. Abu aptiko judesio defektą tikrindami visą diapazoną. Šio atvejo mediana buvo 6,309 s upstream ir 0,366 s Rust versijoje. [Neapdoroti rezultatai](upstream-checkers.json)

## Masė ir inercija

Stačiakampio kūno analitinis etalonas – 0,157 kg ir 0,0005285667 kg·m² apie nurodytą ašį. Abu įrankiai parodė 0,157 kg ir 0,000528567 kg·m² bei teisingai įvertino tinkamą ir per silpną variklį. Penkių porinių kartojimų kiekvienai įvesčiai bendra mediana buvo 4,416 s įdiegtam skill ir 0,223 s Rust (19,8×). [Neapdoroti rezultatai](installed-dynamics.json)

## Visas validate --all Windows

| Vienos tvarkingos detalės eiga | Įdiegtas skill, mediana | Rust, mediana | Laiko santykis |
|---|---:|---:|---:|
| Naujas build aplankas | 92,40 s | 1,47 s | 62,7× |
| Pakartotinė eiga tame pačiame aplanke | 71,53 s | 1,58 s | 45,4× |

Dvi poros kiekvienai būsenai. Visi aštuoni paleidimai baigėsi kodu 0 ir pateikė tą pačią 34 patikrų suvestinę. Įdiegtos naujo aplanko eigos truko 79,14–105,66 s, o pakartotinės 68,35–74,71 s. [Neapdoroti rezultatai](installed-pipeline.json)

## Apimtis

Tai mažų, žinomų modelių ir kontroliuojamų geometrinių defektų matavimas šiame kompiuteryje. Viso pipeline, didelių modelių ir skaitinių sprendiklių trukmė atskirų komandų santykiu neprognozuojama.

## Vienos detalės kelias po drenažo pakeitimų

Tas pats 20 × 20 × 8 mm modelis su tiesia kiauryme validuotas trimis
poromis. Kiekvienas paleidimas gavo naują build aplanką, o komandų tvarka
kaitaliota. Prieš tiesių ekstruzijų optimizavimą `validate --all` mediana
buvo 8,16 s. Po optimizavimo visos validacijos mediana buvo 0,61 s, o
vienos detalės komandos mediana buvo 0,64 s. Abiejų komandų išorinių
matmenų, skylių, sujungtumo ir topologijos patikros praėjo. Testas
matavo vykdomąsias komandas su tuo pačiu jau paruoštu modeliu.

[Prieš optimizavimą](short-path-before-drain-optimization.json) · [Po optimizavimo](short-path-after-drain-optimization.json)
