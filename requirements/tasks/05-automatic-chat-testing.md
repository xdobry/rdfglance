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
