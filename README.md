# widget_hub

Une app de bureau pour gérer les widgets de bureau [Contributions](https://github.com/ANome1/Github_widget) et [Claude Usage](https://github.com/ANome1/claude_usage) : installer, mettre à jour, désinstaller, lancer, arrêter, démarrer avec Windows, et choisir un rendu commun. Écrit en Rust avec egui : fenêtre Windows classique (barre de titre, redimensionnable), aux couleurs des widgets.

![Le hub, thème violet](docs/hub.png)

Chaque widget reste installable seul avec son `Setup.exe` : le hub ne fait que piloter ces installeurs.

## Ce qu'il fait

Deux onglets : **Mes widgets**, les widgets installés, et **Catalogue**, une carte par widget disponible pour l'installer, le mettre à jour ou le désinstaller (second clic « Confirmer »).

Le catalogue se découvre tout seul : chaque dépôt public d'ANome1 qui porte le sujet GitHub `nome-widget` est un widget, décrit par le `widget.json` à la racine de sa branche par défaut. Pour publier un nouveau widget, on lui met ce sujet, son `widget.json` et une release, sans toucher au hub. Une seule lecture de l'API par **Actualiser**, sans jeton. `catalogue.json` n'est plus que la liste intégrée à l'exe pour le premier lancement et le hors-ligne. Un widget dont on retire le sujet reste affiché jusqu'au prochain lancement.

**Dépôts privés.** En bas du Catalogue, on peut coller un jeton GitHub à accès fin (lecture seule sur Contents, limité aux dépôts de widgets). Il est gardé dans le Gestionnaire d'identification de Windows, jamais dans un fichier. Avec lui, le hub liste aussi les dépôts privés d'ANome1 qui portent le sujet, et télécharge leurs releases par l'API. Le jeton ne part que vers `api.github.com` et `raw.githubusercontent.com`. Il n'est jamais renvoyé vers le stockage des fichiers de release, où GitHub redirige. « Retirer le jeton » revient aux seuls dépôts publics.

| Ligne d'un widget | D'où ça vient |
|---|---|
| Logo | `logo` du `widget.json` (PNG carré, lu sur la branche par défaut) |
| Version installée | `DisplayVersion` sous `HKCU\…\Uninstall\{AppId}_is1`, écrit par Inno Setup |
| Dernière version | `releases/latest` de l'API GitHub, au lancement et sur **Actualiser** |
| Lancé ou non | liste des processus, relue toutes les 4 s |
| Démarrer avec Windows | valeur `HKCU\…\Run`, la même que celle du widget et de son installeur |

**Installer** / **Mettre à jour** télécharge l'installeur de la release, compare son SHA-256 à celui que GitHub donne pour le fichier, puis le lance en silencieux (`/VERYSILENT`, sans UAC). Une mise à jour garde le choix « Démarrer avec Windows » et relance le widget s'il tournait. Le hub ne propose jamais une version plus ancienne que celle installée.

**Désinstaller** demande un second clic (« Confirmer ») dans les 4 s, puis lance le désinstalleur du widget.

**Réglages** d'un widget : son rendu (classique ou verre liquide), sa couleur, et ses options à lui, déclarées dans son `widget.json` (position verrouillée, blocs affichés de Claude Usage…). **Même rendu pour tous les widgets** applique un rendu et une couleur à tous ceux installés ; la fenêtre du hub prend la couleur choisie.

Le hub écrit seulement les clés changées dans `%APPDATA%\<widget>\config.json`, sans toucher à la position ni au reste, puis relance le widget s'il tournait (les widgets ne relisent leur config qu'au démarrage). Il attend 1,2 s après le dernier clic, pour ne pas relancer un widget à chaque pastille essayée.

## `widget.json`

Chaque release d'un widget joint un `widget.json` à côté de son installeur :

```json
{
  "schema": 1,
  "id": "claude-usage",
  "name": "Claude Usage",
  "summary": "Limites 5 h et 7 j, sessions et tâches planifiées de Claude",
  "exe": "claude-usage.exe",
  "app_id": "{F1848318-EB9E-49D9-99B2-AE197B03EA03}",
  "run_value": "claude-usage",
  "config_dir": "claude-usage",
  "installer": "Claude-Usage-Setup-{version}.exe",
  "logo": "assets/logo.png",
  "settings": [
    { "key": "locked", "label": "Position verrouillée", "default": false },
    { "key": "sections.today", "label": "Tokens du jour", "default": true }
  ]
}
```

`settings` liste des interrupteurs : `key` est la clé pointée dans la config du widget, `default` la valeur tant que le widget ne l'a pas écrite. `look` et `theme` n'y figurent pas : le hub les gère pour tous.

Le fichier vient d'Internet : un nom d'exe avec un dossier, un `..`, un AppId qui n'a pas la forme d'un GUID ou qui diffère de celui connu du hub, et le fichier est refusé. Sans `widget.json` dans la release, le hub utilise celui de la branche par défaut.

## Construire

```powershell
$env:CARGO_TARGET_DIR = "C:\cargo-target\widget_hub"   # OneDrive bloque target\
cargo test
cargo run
```

Installeur : `installer\build-setup.cmd` (Inno Setup 6), qui produit `dist\Widget-Hub-Setup-X.Y.Z.exe`.

## Bon à savoir

- L'API GitHub accepte 60 lectures par heure sans jeton. Le hub en fait deux par actualisation.
- L'exe n'est pas signé : Windows SmartScreen peut avertir au premier lancement de l'installeur.
- Journal d'erreurs : `%LOCALAPPDATA%\widget-hub\hub.log`.
