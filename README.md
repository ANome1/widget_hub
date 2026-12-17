# widget_hub

Une fenêtre pour gérer les widgets de bureau [Contributions](https://github.com/ANome1/Github_widget) et [Claude Usage](https://github.com/ANome1/claude_usage) : installer, mettre à jour, désinstaller, lancer, arrêter, démarrer avec Windows, et choisir un rendu commun. Écrit en Rust avec egui, même famille visuelle que les widgets.

![Le hub en style classique, thème violet](docs/hub.png)

Chaque widget reste installable seul avec son `Setup.exe` : le hub ne fait que piloter ces installeurs.

## Ce qu'il fait

| Ligne d'un widget | D'où ça vient |
|---|---|
| Capture | `docs/styles.png` du dépôt, lue au tag de la dernière release |
| Version installée | `DisplayVersion` sous `HKCU\…\Uninstall\{AppId}_is1`, écrit par Inno Setup |
| Dernière version | `releases/latest` de l'API GitHub, au lancement et sur **Actualiser** |
| Lancé ou non | liste des processus, relue toutes les 4 s |
| Démarrer avec Windows | valeur `HKCU\…\Run`, la même que celle du widget et de son installeur |

**Installer** / **Mettre à jour** télécharge l'installeur de la release, compare son SHA-256 à celui que GitHub donne pour le fichier, puis le lance en silencieux (`/VERYSILENT`, sans UAC). Une mise à jour garde le choix « Démarrer avec Windows » et relance le widget s'il tournait. Le hub ne propose jamais une version plus ancienne que celle installée.

**Désinstaller** demande un second clic (« Confirmer ») dans les 4 s, puis lance le désinstalleur du widget.

**Apparence** : classique ou verre liquide, six couleurs. Le choix vaut pour le hub et pour chaque widget installé : le hub écrit `look` et `theme` dans `%APPDATA%\<widget>\config.json` sans toucher aux autres réglages, puis relance les widgets ouverts (ils ne relisent leur config qu'au démarrage). Il attend 1,2 s après le dernier clic, pour ne pas relancer les widgets à chaque pastille essayée.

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
  "screenshot": "docs/styles.png"
}
```

Le fichier vient d'Internet : un nom d'exe avec un dossier, un `..`, un AppId qui n'a pas la forme d'un GUID ou qui diffère de celui connu du hub, et le fichier est refusé. Sans `widget.json`, le hub utilise son catalogue intégré (`src/core/catalog.rs`), ce qui couvre les releases 0.1.0 publiées avant la convention.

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
