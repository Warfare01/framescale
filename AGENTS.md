# Instructions du projet FrameScale

## Regle principale

A chaque ajout ou modification : faire un commit et un `git push` sur `main` du depot
`Warfare01/framescale`. Ne jamais laisser de travail dans le dossier sans le pousser.

Meme regle pour les fichiers joints a la release : quand l'installateur ou l'exe change,
remplacer l'ancien fichier joint de la release en cours (`v2.0.2`).

Depuis la 2.0, chaque amelioration sort dans une nouvelle release : on monte la version
(2.0.1, 2.0.2, ...), on construit l'exe et l'installateur, on pousse, puis on cree la
release avec les deux fichiers joints. Les anciennes releases ont ete retirees.

## Langue

Repondre en francais simple. Phrases courtes. Une idee par phrase.

## Verifications avant de pousser

```
cargo build
cargo clippy --all-targets      # doit rester a 0 avertissement
cargo build --release
./target/debug/framescale.exe --selftest
```

## Installateur

```
cargo build --release
"C:\Program Files (x86)\NSIS\makensis.exe" installer\framescale.nsi
```

Resultat : `installer/FrameScale-Setup.exe`. Il n'est pas suivi par git, il va dans la release.

Ne pas lancer l'installateur ni l'exe installé sur la machine de l'utilisateur sans son accord :
cela ecrit des raccourcis et une entree de desinstallation.

## Icone

```
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools\make-icon.ps1
```

Source : `assets/logo.jpg`. Sortie : `assets/logo.png` et `assets/framescale.ico`.

## Carte du code

- `src/overlay.rs` : fenetre de sortie, fil de l'overlay, panneau des compteurs (GDI).
- `src/d3d.rs` : GPU, compilation HLSL, passes de filtres, swap chain.
- `src/shaders/` : `prelude.hlsl` (constantes, helpers) et `entrypoints.hlsl` (filtres).
- `third_party/raw/` : en-tetes AMD MIT (FSR 1, CAS).
- `src/settings.rs` : profils, prereglages, fichiers de configuration.
- `src/engine.rs` : demarrage, arret, raccourcis, profils.
- `src/selftest.rs` : controle sans jeu (`--selftest`).
