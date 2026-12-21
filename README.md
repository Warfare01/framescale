<p align="center">
  <img src="assets/logo.png" alt="FrameScale" width="120">
</p>

<h1 align="center">FrameScale</h1>

<p align="center">Agrandit la fenetre d'un jeu et l'affiche en plein ecran sans bordure, avec un panneau de compteurs en jeu.</p>

<p align="center">
  <a href="https://github.com/Warfare01/framescale/releases/latest"><b>Telecharger la derniere version</b></a>
</p>

![Interface de FrameScale](assets/screenshot-app.png)

FrameScale est une application Windows pour les jeux qui n'ont pas de vrai plein ecran ou qui tournent en resolution basse. Elle capture la fenetre du jeu, l'agrandit avec un filtre de qualite et l'affiche en plein ecran sans bordure. Un panneau discret montre les images par seconde reelles, en haut a droite du jeu.

- **Plusieurs filtres d'agrandissement** : FSR 1 (AMD), CAS (AMD), NIS, Lanczos2, Integer, Sharp bilinear, xBR pour la 2D et le pixel art.
- **Generation d'images (experimentale)** : ajoute une image entre deux images quand le jeu est plus lent que l'ecran.
- **Panneau en jeu** (`Ctrl+Alt+O`) : images par seconde, temps par image, images du jeu, images ajoutees, frequence de l'ecran, minimum du jeu sur 10 s, courbe.
- **Dix prereglages** prets a l'emploi, et tes propres presets.
- **Profils par jeu** : chaque jeu retrouve ses reglages.
- **Raccourcis globaux** : le jeu garde la souris et le clavier.
- **Zone de notification** : fermer la fenetre ne quitte pas, FrameScale reste pres de l'horloge.
- **Quatre langues** : francais, anglais, espagnol et allemand, au choix dans l'application.
- **Leger** : environ 100 Mo de memoire, rien a installer a cote du pilote graphique.
- **Libre et gratuit (GPL-3.0)** : le code est public. Une copie doit rester libre et gratuite aussi.

| Panneau en jeu |
|---|
| ![Panneau des compteurs](assets/screenshot-panel.png) |

## Demarrage rapide

1. Telecharge `FrameScale-Setup.exe` dans la [derniere release](https://github.com/Warfare01/framescale/releases/latest), puis installe-le.
2. Mets le jeu en mode fenetre.
3. Ouvre FrameScale, choisis la fenetre du jeu dans la liste, choisis un prereglage, puis clique sur `Demarrer`.
4. `Ctrl+Alt+O` affiche les compteurs. `Ctrl+Alt+S` demarre ou arrete. `Ctrl+Alt+P` passe au prereglage suivant.

La suite dit ce que fait chaque fonction et comment le projet est construit. Le code est en Rust et ne partage aucun code avec Lossless Scaling. Il reprend des techniques publiques : mise a l'echelle par filtre, capture de fenetre par l'API Windows, et profils par jeu.

## Ce qui marche

- **Capture de fenetre** avec Windows Graphics Capture (Windows 10 1803 ou plus recent). La capture vise la fenetre, pas l'ecran : l'overlay ne se capture pas lui-meme et le jeu peut etre recouvert. Si la fenetre du jeu change de taille en cours de route (passage en plein ecran sans bordure, changement de resolution, redimensionnement), la capture se remet a la nouvelle taille : l'image garde tous les pixels du jeu.
- **Mise a l'echelle** par plusieurs methodes :
  - `Integer` : plus proche voisin, sans melange. Avec `Conserver le ratio`, blocs entiers egaux et image centree avec bandes noires si le rapport n'est pas entier. Avec `Remplir l'ecran`, l'image occupe tout l'ecran (les blocs peuvent etre inegaux si le rapport n'est pas entier).
  - `Lanczos2` : filtre fenetre-sinc 4x4.
  - `FSR 1` : EASU puis RCAS, code officiel AMD (MIT) dans `third_party/raw/ffx_fsr1.h`.
  - `NIS (Lanczos + NVSharpen)` : agrandissement Lanczos2, puis l'affutage adaptatif de NVIDIA Image Scaling (algorithme NVSharpen, licence MIT).
  - `CAS (AMD)` : agrandissement Lanczos2, puis l'affutage adaptatif au contraste d'AMD (FidelityFX CAS, code MIT non modifie dans `third_party/raw/ffx_cas.h`).
  - `Sharp bilinear` : bilinear dont le poids est pousse vers le texel le plus proche. Bon pour la pixel art et les jeux 2D.
  - `Bicubic + CAS` : Catmull-Rom (plus net que Lanczos) suivi d'un affutage adaptatif au contraste, dans l'esprit de CAS.
  - `xBR (2D, pixel art)` : detecte les contours entre pixels et arrondit les coins des pixels. Les aplats restent nets et les diagonales deviennent lisses au lieu d'escaliers. Portage du shader xBR-lv2 de Hyllian (MIT), reecrit pour ce filtre en une passe.
- **Choix de la carte graphique** : le calcul peut tourner sur la carte dediee ou sur la puce integree. Utile sur un portable ou le jeu tourne sur la puce.
- **Cadrage** : remplir l'ecran, ou conserver le ratio avec des bandes noires. Vaut aussi pour `Integer` : `Remplir l'ecran` etire les pixels sur tout l'ecran, `Conserver le ratio` garde des blocs egaux.
- **Ecran de sortie** : l'overlay peut aller sur un autre ecran que celui du jeu.
- **Tearing** : option pour presenter sans synchronisation verticale.
- **Affichage fluide** : avec la synchronisation verticale, l'image attend le rafraichissement de l'ecran sans image sautee ; sans elle, elle s'affiche des qu'une image du jeu arrive. La file d'affichage est limitee a une image pour reduire la latence. La lecture des images se reveille a l'arrivee d'une image de Windows (evenement de la capture), et le dessin se reveille des que cette image est prete : plus d'attente sur le pas de l'horloge Windows (environ 15,6 ms), qui bloquait un jeu rapide vers 60 images par seconde.
- **Plein ecran sans bordure** : la fenetre du jeu recoit un style popup et couvre son moniteur. Le style d'origine est rendu a l'arret. Si la fenetre du jeu remplit deja son ecran sans bordure (par exemple `Plein ecran fenetre` dans Fortnite), FrameScale ne la change pas : certains jeux repondent a un changement de style en passant d'un mode d'affichage a l'autre. Si le jeu remet sa propre bordure au demarrage, FrameScale essaie plusieurs fois, puis abandonne ce mode et continue sur la fenetre telle quelle. Le jeu n'est pas mis au premier plan : c'est l'overlay qui reste devant, pour que cliquer dans le jeu ne cache pas l'image agrandie.
- **Mettre le jeu en fenetre** : un bouton a cote de l'option ci-dessus. Pour un jeu bloque en plein ecran (mode affichage grise, par exemple), FrameScale le met dans une grande fenetre 16:9, proche de la taille de l'ecran (90 % de sa largeur), pour que le jeu dessine presque autant de pixels que l'ecran. Un second clic remet la fenetre comme avant. Le style d'origine revient aussi a l'arret.
- **Generation d'images (experimentale)** : l'overlay presente deux images par image capturee. La seconde est un fondu entre les deux dernieres captures. Il n'y a pas encore de modele de mouvement : c'est la base qui permet de regler la cadence et la latence.
- **Panneau en jeu** : `Ctrl+Alt+O` affiche un panneau sombre en haut a droite du jeu, dans l'esprit du panneau de performance des pilotes AMD. Il donne les images par seconde en grand, le temps reel entre deux images en millisecondes, les images du jeu, les images generees, la frequence de l'ecran et le minimum du jeu sur les dix dernieres secondes (pour voir une chute que la moyenne cache), puis une courbe remplie des dernieres secondes, le filtre actif, la taille capturee et le preset en cours. La souris et le clavier traversent l'image agrandie et le panneau : le jeu les garde.   Lui et l'image reviennent devant quand une autre fenetre passe au-dessus (verifie dix fois par seconde) : FrameScale ne les remonte que si besoin, sans clignotement ni redessin inutile.

  Les chiffres viennent des horodatages des images que le jeu donne a la capture, sur une fenetre glissante d'une demi-seconde, assez courte pour montrer une chute. La lecture des images tourne dans son propre fil : un filtre lent ne change plus le chiffre du jeu. La synchronisation verticale et la vitesse de nos propres filtres ne changent donc plus le chiffre du jeu. Le grand nombre est la somme : images du jeu plus images ajoutees. Une file d'horodatages sans nouvelle image retombe a 0 au bout d'une demi-seconde, pour ne pas afficher un chiffre fige.

  Depuis Windows 11 24H2, Windows ne livre qu'environ 60 images par seconde a une capture de fenetre, sauf si l'application demande un intervalle plus court. FrameScale demande le plus court (`IGraphicsCaptureSession5::MinUpdateInterval`), sinon le chiffre restait bloque vers 50. Quand le jeu va plus vite que l'ecran, la generation d'images se coupe et l'image n'attend plus l'ecran : cette attente ralentissait la lecture et faussait le chiffre.

  Si le jeu dessine moins de pixels que la zone affichee (par exemple une fenetre 1280x720 sur un ecran 1920x1080), l'interface l'ecrit sous les compteurs et indique quoi faire : cocher `Plein ecran sans bordure` puis relancer (ou appuyer sur `Ctrl+Alt+B`), ou monter la resolution dans le jeu. L'avertissement ne s'affiche pas avec les filtres de pixel art (`Integer`, `xBR`), qui agrandissent les blocs exprès. Une image de petite taille agrandie en 1440p ou en 4K reste forcement moins nette qu'une image native.

  Limite : la capture d'une fenetre ne recoit pas plus d'images que l'ecran n'en affiche. Sur un ecran a 210 Hz, un jeu qui calcule 300 images/s est compte a 210 au plus, car Windows ne compose la fenetre que 210 fois par seconde. C'est une limite de la capture, pas un plafond de FrameScale. La cadence de calcul du jeu au-dela se lit autrement, avec une session ETW sur les fournisseurs `Microsoft-Windows-DXGI` et `Microsoft-Windows-D3D9`, comme le font PresentMon (Intel, MIT) et les compteurs open source du meme genre. Cette methode demande les droits administrateur ; elle n'est pas encore branchee.
- **Pause quand le jeu se cache** : si le jeu minimise ou masque sa fenetre (Alt+Tab, changement de mode d'affichage), l'image et le panneau se cachent et la mise a l'echelle attend. Elle reprend seule quand le jeu revient, sans relancer le traitement.
- **Nouvelle fenetre du jeu** : si la fenetre choisie se ferme, ou reste cachee plus d'une seconde et demie alors que le jeu en montre une autre (ecran de demarrage d'Unreal qui laisse place au jeu, redemarrage, changement de mode), FrameScale prend la plus grande fenetre du meme executable et relance la capture. Un masquage court (changement de mode d'affichage, chargement) garde la meme fenetre : l'image se met en pause puis revient seule. Si le jeu n'a plus de fenetre, le traitement s'arrete.
- **Raccourcis globaux** : demarrer/arreter (`Ctrl+Alt+S`), basculer le plein ecran sans bordure (`Ctrl+Alt+B`), passer au filtre suivant (`Ctrl+Alt+F`), afficher les compteurs (`Ctrl+Alt+O`), passer au preset suivant (`Ctrl+Alt+P`). Ils marchent quand le jeu a le focus et se changent dans l'interface. Si un autre programme possede deja une combinaison, FrameScale la surveille au clavier : le raccourci marche quand meme. L'interface affiche l'etat de chaque combinaison sous la section `Raccourcis`.
- **Profils par jeu** : un profil par nom d'executable, enregistre dans `%APPDATA%\FrameScale\profiles.json`. La liste permet de charger un profil d'un clic. La derniere fenetre choisie est selectionnee au lancement. Le dernier preset applique est retenu : un jeu sans profil enregistre demarre avec lui, apres un redemarrage aussi.
- **Demarrage automatique** : le traitement commence seul quand la fenetre du jeu choisi passe au premier plan.
- **Zone de notification** : fermer la fenetre ne quitte pas. FrameScale reste dans la zone de notification, a cote de l'heure, et le traitement du jeu continue. Un clic sur l'icone rouvre la fenetre. Un clic droit propose `Ouvrir FrameScale` et `Quitter FrameScale`.
- **Langue** : le selecteur de la section Application met toute l'interface en francais, anglais, espagnol ou allemand. Le choix est garde dans les reglages. Le panneau des compteurs et le menu de l'icone suivent aussi.
- **Lancement avec Windows** : ajoute ou retire l'application de la liste de demarrage (cle `HKCU\...\Run`, valeur `FrameScale`).
- **Reglages par defaut** : un bouton remet FSR 1, nettete 0,35 et la synchronisation verticale, sans enregistrer.
- **Une seule instance** : un deuxieme lancement affiche un message et s'arrete, pour eviter deux overlays sur le meme jeu.
- **Aide dans l'interface** : chaque reglage a une info-bulle, et une section `Aide` dit ce que fait chaque filtre.
- **Journal** : les erreurs vont dans `%APPDATA%\FrameScale\log.txt`. Le bouton `Ouvrir le journal` l'affiche.

## Lien avec AMD Software

AMD Software: Adrenalin Edition n'a pas d'API publique pour ajouter un module. On ne peut donc pas afficher FrameScale dans sa fenetre, ni changer ses reglages depuis FrameScale.

Ce que FrameScale fait :

- il lit l'installation dans le registre (`HKLM\SOFTWARE\AMD\CN`) : edition, version du paquet, version du pilote ;
- il affiche ces valeurs dans la section `Application` ;
- un bouton lance `RadeonSoftware.exe`.

Pour les compteurs, FrameScale utilise **ADLX** (AMD Device Library eXtra), la bibliotheque d'AMD. La DLL `amdadlx64.dll` vient avec le pilote, donc il n'y a rien a installer. Il n'existe pas de crate Rust pour ADLX : `src/adlx.rs` declare les tables de fonctions a la main, d'apres les en-tetes publics du SDK (`ISystem.h`, `IPerformanceMonitoring.h`).

Ce que FrameScale lit : charge du GPU, temperature, frequence du coeur et frequence de la memoire. Une lecture par seconde, sur un thread separe. La section `Application` affiche ces valeurs. Si ADLX refuse de s'ouvrir, l'erreur va dans le journal et le reste de l'application marche normalement.

Non branche pour l'instant : FreeSync, reglages 3D et reglages de performance. Les interfaces existent dans le meme SDK (`IDisplays.h`, `I3DSettings.h`).

## Prereglages

La section `Mise a l'echelle` propose une liste deroulante de presets. Choisis un nom dans la liste pour l'appliquer, ou appuie sur `Ctrl+Alt+P` pour passer au suivant. Un preset ne touche ni la fenetre visee, ni les raccourcis, ni l'ecran, ni la carte graphique. Clique sur `Enregistrer le profil` pour garder le resultat pour ce jeu.

Pour garder tes propres reglages : ecris un nom dans le champ, puis clique sur `Enregistrer ce preset`. Il apparait a la fin de la liste, et `Supprimer ce preset` le retire. Les presets enregistres sont dans `%APPDATA%\FrameScale\profiles.json`, avec les profils. Un profil enregistre avec l'ancien preset `Pixel art` (blocs entiers, bandes noires) passe seul a `Remplir l'ecran` au premier lancement de la 2.0.7.

| Prereglage | Filtre | Sync | Gen. | Remarque |
|---|---|---|---|---|
| Performance | Sharp bilinear, nettete 0.20 | non, tearing | non | Le moins de calcul |
| AMD | CAS (AMD), nettete 0.45 | non, tearing | non | Pense FreeSync, compteurs allumes |
| NVIDIA | NIS, nettete 0.50 | oui | non | Pense G-Sync |
| Qualite | FSR 1, nettete 0.45 | oui | non | Meilleur rendu fixe |
| Competitif | CAS (AMD), nettete 0.35 | non, tearing | non | Temps de reponse d'abord |
| Petite carte | Lanczos2, nettete 0.25 | oui | non | Pour une puce integree |
| Pixel art | Integer | oui | non | Blocs nets, sans melange, remplit l'ecran |
| Fluidite | FSR 1, nettete 0.45 | oui | oui | Pour un jeu bloque a 30 images/s |
| AMD + images | CAS (AMD), nettete 0.40 | non, tearing | oui | CAS et generation, pour FreeSync |
| NVIDIA + images | NIS, nettete 0.50 | oui | oui | NVSharpen et generation, pour G-Sync |

La generation d'images d'AMD et de NVIDIA (Fluid Motion Frames, Smooth Motion, DLSS 3) tourne dans le pilote et demande des vecteurs de mouvement. Ici, l'image ajoutee est un fondu entre deux images capturees, avec un garde-fou contre le dedoublement. Ce n'est pas leur algorithme.

## Logo et captures

Le logo est dans `assets`. `assets/logo.png` sert au README, et `assets/framescale.ico` sert a l'installateur (icone du programme et de la desinstallation). Les captures du README sont `assets/screenshot-app.png` (interface) et `assets/screenshot-panel.png` (panneau en jeu).

Pour le refaire apres avoir change l'image source :

```
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools\make-icon.ps1
```

L'icone contient six tailles, toutes en bitmap : `rc.exe` refuse les entrees PNG d'un `.ico`. Les tailles 16 et 32 pixels servent a la barre des taches et aux raccourcis.

L'icone et la version sont aussi gravees dans `framescale.exe` : `build.rs` compile `res/framescale.rc` avec `rc.exe` du Windows SDK. Le raccourci de bureau, la barre des taches et l'explorateur affichent donc le logo. Si `rc.exe` manque, la compilation continue avec l'icone par defaut.

Pour controler le resultat :

```
powershell.exe -NoProfile -ExecutionPolicy Bypass -File tools\check-exe.ps1
```

## Installateur

L'installateur se construit avec NSIS 3 (`installer/framescale.nsi`) :

```
cargo build --release
"C:\Program Files (x86)\NSIS\makensis.exe" installer\framescale.nsi
```

Resultat : `installer/FrameScale-Setup.exe` (environ 1,9 Mo).

Il laisse choisir le dossier d'installation : la page `Dossier de destination` s'affiche toujours. Il propose aussi la licence, le raccourci de bureau, le menu Demarrer, et une desinstallation propre.

Installation sans fenetre, dans un dossier choisi :

```
FrameScale-Setup.exe /S /D=C:\Games\FrameScale
```

Desinstallation sans fenetre : `"C:\Games\FrameScale\Uninstall.exe" /S`.

Les profils de `%APPDATA%\FrameScale` restent en place apres la desinstallation.

## Construire et lancer

```
cargo build --release
.\target\release\framescale.exe
```

Il faut la chaine MSVC (Visual Studio Build Tools) et un GPU compatible Direct3D 11.

Pour verifier l'installation sans lancer l'interface :

```
.\target\release\framescale.exe --selftest
```

Ce mode liste les cartes graphiques, compile les shaders, agrandit une image de test avec toutes les methodes, capture une petite fenetre de test, puis ecrit les resultats en images `.bmp` dans `%TEMP%\framescale-selftest`.

Pour voir ce que fait le programme sans jeu :

```
.\target\release\framescale.exe --demo
```

Ce mode ouvre une petite fenetre de demonstration : un damier qui defile, des traits fins pour juger la nettete, et le panneau des compteurs allume. L'overlay l'agrandit en plein ecran. Il utilise le dernier profil choisi, ou FSR 1. La touche `Echap` ferme la demonstration.

Utilisation : mettre le jeu en mode fenetre, choisir sa fenetre dans la liste, choisir la methode, puis `Demarrer`.

## Generation d'images

Case `Generer une image entre deux images`. Pour que la cadence soit stable, la frequence du jeu doit rester un peu sous la moitie de celle de l'ecran (par exemple 55 images/s sur un ecran a 120 Hz).

Etat actuel : fondu simple, cout quasi nul, avec un garde-fou. La ou les deux images diffèrent beaucoup (mouvement rapide, changement de scene), l'image la plus recente est repetee au lieu d'etre melangee. Cela evite l'image doublee. La ou elles se ressemblent, le fondu donne une image intermediaire propre.

La seconde image n'est ajoutee que si le jeu est vraiment plus lent que l'ecran. Les horodatages de capture donnent la cadence du jeu, sans etre fausses par notre propre rythme. Deux seuils evitent que le choix clignote : generation au-dessus de 1,6 fois la duree d'un rafraichissement, arret en dessous de 1,25 fois.

Prochaine etape : remplacer le fondu par un modele de mouvement dans `Scaler::blend` et `PairBuffers` : RIFE 4.25 lite en ONNX Runtime avec le moteur DirectML, calcule a resolution reduite. Mesure a faire avant : sur une RX 9060 XT, RIFE 4.26 en DirectML prend environ 30 ms par image en 1080p, ce qui suffit pour du 30 vers 60, pas pour du 60 vers 120.

Restent a faire pour la qualite : masque de HUD, detection de changement de scene, retour a l'image reelle quand le mouvement n'est pas fiable.

## Pourquoi pas DLSS, ni FSR 3.1, ni FSR 4

Ces trois techniques sont temporelles : elles demandent, a chaque image, la couleur, la profondeur, les vecteurs de mouvement du jeu et le jitter de la camera. Une capture de fenetre ne les a pas. Sans ces donnees, elles accumulent les anciennes images et donnent du flou et des trainees.

De plus :

- DLSS et DLSS Frame Generation sont des DLL signees par NVIDIA, utilisables seulement dans une application D3D12 ou Vulkan qui integre Streamline.
- FSR 4 est distribue uniquement en binaire signe, et exige une Radeon RX 6000, 7000 ou 9000.

Les utiliser demanderait une injection dans le jeu, comme le fait OptiScaler. C'est un autre projet, avec un risque de ban sur les jeux a anti-triche.

## Ce qui vient de Lossless Scaling, et ce qui ne peut pas en venir

Refait ici, ecrit dans ce depot : tous les filtres ci-dessus (dont xBR, d'apres le shader xBR-lv2 de Hyllian, licence MIT), le cadrage, la capture de fenetre, le plein ecran sans bordure, les raccourcis, les profils par jeu, le choix de l'ecran, le tearing et la base de generation d'images.

Pas repris, et pourquoi :

- **LS1** : filtre maison de Lossless Scaling, ferme. Rien a reprendre sans copier.
- **Le modele LSFG** : le modele de generation d'images est proprietaire. `lsfg-vk` le charge depuis `Lossless.dll` de ton installation ; ce n'est pas une source libre, et sa licence est CC BY-NC-ND.
- **Anime4K** : les shaders sont en GLSL sous licence MIT. Le port en HLSL reste a faire, il n'est pas commence.
- **Interface, icone, textes** : refaits ici, pas copies.

## Jeux en ligne (Rocket League, Fortnite)

- Les deux jeux utilisent Unreal Engine et Easy Anti-Cheat. La capture de fenetre de Windows passe par le bureau, sans injection dans le jeu ; c'est la methode que les anti-triches autorisent d'ordinaire.
- Choisir le mode **Plein ecran fenetre** (ou **Sans bordure**) dans les options video du jeu. Le mode **Plein ecran** exclusif n'est ni capturable ni recouvrable par l'overlay. Dans Fortnite, ce reglage s'appelle en general `Windowed Fullscreen` (`Plein ecran fenetre`) ; dans Rocket League, `Borderless` (`Sans bordure`). Ces noms peuvent changer selon la langue et la version du jeu.
- Si le mode fenetre est grise ou refuse, cocher `Plein ecran sans bordure` ou cliquer sur `Mettre le jeu en fenetre`. Quand la fenetre du jeu remplit deja l'ecran sans bordure, FrameScale ne la change pas.
- Fortnite cree une petite fenetre d'ecran de demarrage avant la fenetre du jeu. Si c'est elle qui a ete choisie, FrameScale reprend tout seul la fenetre du jeu quand elle disparait. Si Fortnite repasse tout seul en mode fenetre 1280x720 (bug connu du jeu), FrameScale suit la nouvelle taille sans relancer la capture : remets `Plein ecran fenetre` dans ses options.
- En cas de saccades dans Fortnite, essayer le mode de rendu `Performance` dans le jeu, et y desactiver les compteurs d'images par seconde et les overlays des autres logiciels. Si le jeu tombe a 30 images/s quand FrameScale tourne, cliquer dans la fenetre du jeu pour qu'il garde le premier plan, et verifier qu'aucune limite de cadence en arriere-plan n'est active (jeu, pilote graphique, Windows).
- La generation d'images ajoutee est un fondu : sur un jeu rapide, la laisser desactivee (presets `Competitif` ou `Qualite`).
- Pour la nettete, le jeu doit dessiner le plus de pixels possible : choisir dans le jeu la resolution de l'ecran, et cocher `Plein ecran sans bordure` (ou cliquer sur `Mettre le jeu en fenetre`, qui ouvre une fenetre 16:9 a 90 % de l'ecran). Le panneau des compteurs et l'interface montrent la taille capturee (`Capture 1280x720 → 1920x1080`, par exemple) : si le premier nombre est plus petit que le second, FrameScale agrandit une image de petite taille. Le filtre `FSR 1` (preset `Qualite`) donne le meilleur rendu dans ce cas.

## Limites connues

- Un jeu en **plein ecran exclusif** n'est pas capturable : le mettre en plein ecran fenetre, ou cliquer sur `Mettre le jeu en fenetre`.
- Si le mode fenetre est grise dans un jeu (souvent quand sa generation d'images DLSS/FSR est active), le desactiver dans le jeu pour debloquer le choix, ou utiliser `Mettre le jeu en fenetre`.
- La generation d'images reste un fondu simple entre deux images, sans modele de mouvement.
- `NIS` reprend l'algorithme d'affutage NVSharpen de NVIDIA Image Scaling, rewrite en pixel shader (`PSNvSharpen`). L'agrandissement, lui, utilise notre Lanczos2 : le noyau a 6 phases du SDK n'est pas encore repris.
- `Bicubic + CAS` est une version simple de CAS, pas le code d'AMD.
- Anime4K et LS1 ne sont pas disponibles.
- Le rendu fait un seul passage par image, sans vecteurs de mouvement. FSR 1 est un filtre spatial, c'est donc le cas normal.
- Pas de gestion du changement de resolution du moniteur en cours de route.

## Licences

Le code de ce depot est sous licence GNU GPL v3 (voir `LICENSE`). Tu peux l'utiliser et le partager librement. Une version modifiee que tu distribues doit rester sous la meme licence, avec son code source. Une copie fermee ou payante n'est pas permise. Les versions publiees jusqu'a 0.1.5 etaient sous licence MIT.
Les fichiers `third_party/raw/ffx_a.h`, `third_party/raw/ffx_fsr1.h` et `third_party/raw/ffx_cas.h` viennent de FidelityFX FSR 1 et FidelityFX CAS (AMD, licence MIT, texte inclus dans les fichiers).
L'affutage NIS suit l'algorithme NVSharpen de NVIDIA Image Scaling (NVIDIA, licence MIT) : fenetre de luma 5x5, carte de contours et quatre directions. Le code HLSL est ecrit ici, sans copie du fichier du SDK.
Le filtre xBR est un portage en HLSL du shader xBR-lv2 de Hyllian (Copyright (C) 2011-2016 Hyllian, licence MIT, avec des idees du shader SABR de Joshua Street), adapte a la passe unique de FrameScale.
