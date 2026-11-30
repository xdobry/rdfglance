# Motivation

Ich möchte automatisch die Fähigkeiten des Model (z.B lokales model) und MCP testen.
Es sollten in yaml vorgefertigte chats authomatisch durchgeführt werden.
Ich möchte im Prinzip das authomatisch testen, was ich immer wieder in einem neuen github copilit sitzung
testet.
Dabei sollten als Ergebniss ein html report generiert werden in dem wird dargestet.
- Frage des Users (aus der yml datei)
- Antwort des Agenten
- Benutzte mcp tools (mit argumenten und antworten)
- Screen shot wenn in chat test aufgerdert

Der chat test wird als eine yaml Datei spezifiziert.
Hier steht der Mögliche aufbau.
Das sollte ermöglichen die Leistungsfähigkeit des MCP, Modelle und später auch agenten zu message und zu vergleichen.

```
chat-test:
  - user: load dataset form sample-rdf-data/programming_languages.ttl
    expected_tool: load_data
  - user: what is the data about
  - user: what are central programming languages. Show it in visual graph
    take_screen_shot: true
  - user: who has designed the most programming languages
  - user: what is most central dynamic language
```

# Technische Rahmen

- Es für den Tests sollte der mcp der app verwendet werden
- Es sollte der Aktuelle projekt aus context verwendet werden
- Es sollte copilot agent für das testen benutzt werden. Duch entsprechende python library (github copilot python sdk)
- Der Test code soll in python geschrieben sein. Struktuiert und offen auf die Erweiterungen wie
  - genaue protokolle des Agenten aufrufs zu llm
  - messunge der Zeiten
  - ai unterstütze bewerden der antworten.
- Der chat test sollte in der Datei `test\chat-test.py` kodierte werden


# How implemented it

Es gibt inzwischen eine deutlich passendere Lösung: das **GitHub Copilot SDK**. Damit kannst du Copilot programmgesteuert aus Python starten, Fragen senden, deinen MCP-Server anbinden und die Agenten-Events einschließlich Tool-Aufrufen protokollieren. Es verwendet dieselbe Agenten-Laufzeit wie Copilot CLI.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://github.com\&sz=32)

GitHub+1


## **1. Welche Python-Bibliotheken brauchst du?**

Für einen ersten Testbericht brauchst du erstaunlich wenig.

| Bibliothek              | Zweck                                                     |
| ----------------------- | --------------------------------------------------------- |
| `microsoft-copilot-sdk` | Copilot-Sessions starten, Fragen senden, Events empfangen |
| `asyncio`               | Asynchrone Agentenläufe verwalten                         |
| `json`                  | Testfragen und Ergebnisse speichern                       |
| `html`                  | HTML-Ausgabe sicher erzeugen                              |
| `pathlib`               | Dateien und Pfade verwalten                               |

Die letzten vier Module gehören zur Python-Standardbibliothek.

Installation:

```
py -3.11 -m venv .venv
.venv\Scripts\activate

python -m pip install --upgrade pip
pip install microsoft-copilot-sdk
```


Für den Anfang würde ich bei den Standardbibliotheken bleiben.

## **2. GitHub-Konto verbinden**

Du musst kein eigenes OAuth-System in Python implementieren. Das SDK kann die gespeicherten Anmeldedaten von Copilot CLI verwenden.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://docs.github.com\&sz=32)

GitHub Dokumente+1



Installiere GitHub Copilot CLI nach der offiziellen Anleitung und führe in PowerShell aus:

```
copilot login
```

Es öffnet sich der Browser. Melde dich mit deinem GitHub-Konto an und bestätige die Autorisierung für GitHub Copilot CLI.

Anschließend kannst du prüfen:

```
copilot
```

Im CLI kannst du mit `/user` das angemeldete Konto überprüfen. Danach kannst du die CLI wieder schließen.

Die Anmeldung wird lokal gespeichert – unter Windows standardmäßig in der Windows-Anmeldeinformationsverwaltung. Dein Python-Code muss also normalerweise weder dein GitHub-Passwort noch einen Token enthalten.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://docs.github.com\&sz=32)

GitHub Dokumente+1



Wichtig: Das ist die Anmeldung für Copilot, nicht einfach nur ein GitHub-PAT für die GitHub REST API. Für die Verwendung der Copilot-Modelle brauchst du einen entsprechenden Copilot-Zugang oder eine andere unterstützte Authentifizierung.

## **3. MCP-Server direkt an Copilot anbinden**

Das SDK unterstützt MCP-Server über `stdio` und HTTP. Für deinen Rust- oder Python-MCP-Server kannst du ihn als lokalen Prozess starten lassen.&#x20;

[image](https://www.google.com/s2/favicons?domain=https://docs.github.com\&sz=32)

GitHub Docs+1



Die Konfiguration sieht im aktuellen Python-SDK beispielsweise so aus:

```
mcp = {    "servers": {        "rdfglance": {            "type": "local",            "command": "python",            "args": ["-m", "rdfglance_mcp"],            "tools": ["*"],            "timeout": 30000,        }    }}
```



```
import asyncioimport dataclassesimport htmlimport jsonimport sysfrom pathlib import Pathfrom copilot import CopilotClientfrom copilot.session import PermissionHandlerBASE_DIR = Path(__file__).parentQUESTIONS_FILE = BASE_DIR / "questions.json"REPORT_FILE = BASE_DIR / "report.html"# ---------- Helpers ----------def to_dict(obj):    """Convert SDK event data to a JSON-compatible dictionary."""    if isinstance(obj, dict):        return obj    if dataclasses.is_dataclass(obj):        return dataclasses.asdict(obj)    if hasattr(obj, "model_dump"):        return obj.model_dump()    try:        return vars(obj)    except TypeError:        return {"value": str(obj)}
```

