# Kestrel per Windows

Kestrel è un assistente desktop open source per Windows x64. Puoi chiedere indicazioni sullo schermo, simulare un'attività o attivare Drive Auto. Il motore è scritto in Rust. Tauri 2 include nell'eseguibile l'interfaccia HTML, CSS e JavaScript per WebView2. Per usare l'app non servono Node, Python o il toolchain Rust. Le implementazioni macOS e Linux sono incomplete.

[Manuale in inglese](../README.md) · [Provider](providers.md) · [Sicurezza](../SECURITY.md)

![Barra di Kestrel con Drive Auto](assets/hud-drive.png)

## Primo avvio

1. Estrai lo ZIP. Esegui **kestrel.exe** nella normale sessione Windows, senza privilegi amministrativi. Serve il runtime Microsoft Edge WebView2. L'app è portatile e la build locale è priva di firma Authenticode.
2. Apri **Impostazioni → Connessione** dall'ingranaggio sulla barra o dall'icona nell'area di notifica. Al primo avvio, o se il modello non è configurato, si apre anche il pannello delle impostazioni.
3. Scegli un servizio tra quelli descritti di seguito. Salva le modifiche prima di eseguire le prove.
4. Usa **Test connessione** per leggere il catalogo. Con **Prova visiva**, Kestrel invia al modello di pianificazione selezionato un'immagine generata con due rettangoli e verifica dove indica il rosso. La prova può consumare quota e non acquisisce il desktop.
5. Prepara una finestra di prova senza dati personali. In **Schermo e privacy → App privata** selezionala e scegli **Imposta app**. Prova in **Dry-Run** con «Descrivi la finestra e indica il prossimo passo». Poi prova **Guida** con «Indicami dove dovrei cliccare per aprire il menu File».

### GemRouter da Freefall

In **Connessione** scegli **Importa GemRouter** e leggi la conferma. **Importa e abilita cloud** sovrascrive le impostazioni di Kestrel, sostituisce la chiave Gemini, elimina la chiave OpenAI salvata in Kestrel e abilita il cloud. L'importazione legge esclusivamente i parametri `GEMINI_API_KEY` e `FREEFALL_GEMINI_BASE_URL` dal file `%USERPROFILE%\.config\freefall-gemrouter\.env.gemrouter`. Il profilo originale resta invariato. Controlla l'host e i modelli prima di condividere contenuti reali.

Il profilo configura pianificazione, alternative, localizzazione degli elementi, valutazione del rischio, trascrizione e Live. Se vuoi conservare altre impostazioni o chiavi, configura manualmente **Gemini / GemRouter** e i modelli desiderati.

Il pianificatore propone comandi a partire da una schermata. Live usa strumenti su WebSocket. Decision stima il rischio di una proposta. Kestrel richiede a GemRouter di mantenere il modello per tutta la singola chiamata e confronta le dichiarazioni disponibili negli header e in `modelVersion`. Una discrepanza invalida la risposta. Quando il server omette i metadati di routing, la chiamata resta compatibile e **Attività** mostra «modello non dichiarato». Le alternative configurate in Kestrel sono tentativi distinti, ciascuno con il suo ID. I dettagli tecnici sono in [Guida ai provider](providers.md).

### Modelli locali e altri servizi

L'avvio predefinito usa solo servizi locali. L'eseguibile non contiene modelli. Occorre avere un server compatibile in esecuzione e un modello visivo capace di seguire istruzioni e restituire coordinate.

| Servizio | Indirizzo locale predefinito |
| --- | --- |
| Ollama | `http://127.0.0.1:11434/v1` |
| LM Studio | `http://127.0.0.1:1234/v1` |
| vLLM | `http://127.0.0.1:8000/v1` |

Per Ollama il modello iniziale è `qwen2.5vl:7b`. Inserisci l'ID effettivamente disponibile sul server. Per un server con indirizzo diverso seleziona **Compatibile con OpenAI**. Per Google Gemini, OpenAI, OpenRouter o altri servizi remoti, abilita **Consenti servizi cloud**, indica la chiave corretta e configura gli host HTTPS consentiti. Una lista vuota non limita i nomi host. Per le alternative usa i nomi completi col prefisso del servizio, ad esempio `ollama:qwen2.5vl:7b`. La disponibilità del catalogo, del modello visivo, della trascrizione e di Live dipende dal provider.

### Microfono e altoparlanti

In **Modelli e voce → Dispositivi audio** seleziona un ingresso e premi **Prova microfono**. Parla per tre secondi. Il misuratore si aggiorna durante la prova e mostra il picco al termine. Solo il livello arriva al pannello, senza scrivere l'audio su disco o inviarlo a un modello. La prova funziona anche prima di salvare.

Se un mixer virtuale restituisce solo silenzio, confronta il suo livello con quello dell'ingresso fisico delle cuffie. Premi **Salva** per usare il dispositivo scelto nella dettatura e in Live. Kestrel lascia invariata la scelta di Windows. Se un microfono selezionato esplicitamente si scollega, ricollegalo o usa **Aggiorna** e seleziona un altro ingresso. **Prova altoparlanti** invia un tono breve all'uscita predefinita.

## Uso e arresto

| Modalità | Effetto |
| --- | --- |
| **Dry-Run** | Mostra le azioni proposte sull'immagine corrente. Nessun input al desktop. |
| **Guida** | Mostra indicazioni e segni sull'overlay. Rimuovili con **Pulisci**. |
| **Background** | Richiede un'app privata. Usa i controlli accessibili tramite Windows UI Automation. Un campo modificato tramite `ValuePattern` viene sostituito per intero. I controlli incompatibili vengono rifiutati. |
| **Drive Auto** | Usa subito il mouse e la tastiera reali per le azioni ordinarie. Convalida il bersaglio prima di agire. Tab e Invio richiedono comandi separati. |

- **Drive Auto** esegue le azioni ordinarie senza conferma. Per quelle sensibili, con stima richiesta ma assente, o con rischio pari o superiore alla soglia (al massimo 75%) chiede **Approva una volta**. Anche i comandi vocali privi di trascrizione possono richiedere conferma. Il valutatore locale usa parole chiave e può sbagliare. **Background** chiede sempre conferma. **Rifiuta** o la scadenza di 60 secondi bloccano l'azione. Il pianificatore acquisisce una nuova immagine per verificarne l'effetto.
- In Drive un comando diretto come «Chiudi Opera» identifica un’unica finestra visibile sullo schermo selezionato o nel processo privato. Funziona anche con Chrome, Edge, Firefox e Brave. Kestrel invia una sola richiesta di chiusura a Windows e verifica l'esito. Lascia all'utente eventuali finestre di salvataggio. Con testo o dettatura il comando riconosciuto evita la pianificazione visiva. In Live la voce richiede lo strumento corrispondente e la conferma se la trascrizione è incerta.
- **Stop**, il menu dell'area di notifica o **Esc due volte entro 900 ms** interrompono l'attività. La scorciatoia richiede il monitor globale. Se il monitor manca, Drive e Background restano disabilitati. Stop non annulla azioni già eseguite o dati già inviati.
- Per dettare tieni premuto il microfono oppure **Ctrl+Spazio** e rilascia per inviare. Il limite è di 60 secondi. La trascrizione parte disattivata nel profilo locale. Controlla **Modelli e voce** per configurarla.
- **Live** avvia una sessione con microfono e immagini aggiornate, anche quando si digita. Per chiuderla premi di nuovo **Live** o **Stop**. La riproduzione vocale è configurabile.
- Il salvataggio delle impostazioni e il cambio di app privata riportano la modalità a Dry-Run. Per terminare il processo usa **Esci** nell'area di notifica.

## Privacy e aggiornamento

**Anche Dry-Run e Guida acquisiscono immagini.** Con un provider remoto, schermate, testo, informazioni sui controlli accessibili, istruzioni associate all'app e audio delle funzioni vocali possono essere trasmessi al servizio configurato. Questo vale anche per eventuali modelli alternativi e di valutazione. Non inserire credenziali nei comandi o nelle note.

- L'app privata è vincolata al processo e all'istante di avvio. Viene acquisita la finestra visibile con titolo più in alto di quel processo. Se ne ha diverse, può cambiare la finestra acquisita. La selezione vale per la sessione. In caso di errore Kestrel interrompe l'acquisizione privata senza passare allo schermo intero.
- Chiudi contenuti riservati prima dell'uso. Le maschere usano informazioni di Windows e dei controlli accessibili. Non possono riconoscere ogni campo personalizzato, segreto mostrato in chiaro o contenuto sensibile. Evita app elevate, desktop protetti e operazioni irreversibili.
- Il profilo si trova in `%USERPROFILE%\.config\kestrel\config.toml`. Le chiavi sono associate all'indirizzo del servizio e protette tramite DPAPI dell'utente Windows. Le preferenze e le note sono leggibili nel file. Cambiando indirizzo può essere necessario reinserire la chiave.
- I vecchi profili senza credenziali protette ripartono con cloud e pulizia degli appunti disattivati. Il vecchio `secrets.env` viene ignorato e resta sul disco. Reinserisci le chiavi oppure importa il profilo. Le build precedenti potevano incorporare chiavi in fase di compilazione. Evita di distribuirle.
- **Attività** conserva fino a 200 eventi nella memoria del processo. Questa versione non registra automaticamente i turni in file JSONL. La pulizia degli appunti al termine di Drive o Background è facoltativa e cancella anche eventuali contenuti copiati nel frattempo.

## Diagnostica

| Sintomo | Verifica |
| --- | --- |
| L'app sembra già aperta | Cerca Kestrel nell'area di notifica e scegli **Mostra o nascondi barra**. |
| Catalogo disponibile ma prova visiva fallita | Verifica l'ID esatto, la capacità visiva e il supporto per immagini del server. La prova usa il modello selezionato senza passare alle alternative. |
| Mancano i tasti globali o l'acquisizione è bloccata | Leggi **Attività**, verifica WebView2 e riavvia l'app nella sessione interattiva. |
| Finestra assente, cambiata o coperta | Ripristina la finestra, chiudi eventuali finestre sovrapposte, aggiorna l'elenco e seleziona di nuovo l'app. |
| Le indicazioni appaiono sul monitor sbagliato | In **Schermo e privacy** scegli il monitor della finestra e salva. |

L'autotest locale apre tre finestre nascoste, controlla il caricamento degli asset, i permessi IPC, la conferma e l'esclusione dalla cattura. Non usa profilo personale, modelli o microfono. Da PowerShell nella cartella estratta esegui

```powershell
$test = Start-Process -FilePath .\kestrel.exe -ArgumentList --self-test -WindowStyle Hidden -PassThru -Wait
$test.ExitCode
```

Il codice `0` indica successo. I codici da 10 a 13 indicano problemi di avvio delle finestre, da 14 a 17 o 23 problemi con la conferma, 18 o 19 problemi di permessi, 20 mancata protezione della cattura, 21 o 22 errori dei comandi IPC e 24 o 25 errori nel posizionamento o nel disegno del mirino. Il mirino indica la posizione fisica del cursore. Durante una conferma diventa dorato e rimane sul bersaglio proposto mentre sposti il mouse per approvare. L'overlay è escluso dalle catture di Windows.

## Sviluppo e rilascio

Nel repository usa Rust stabile per `x86_64-pc-windows-msvc`, Visual Studio Build Tools con C++ e Windows SDK, WebView2 e PowerShell 7. Dalla radice del progetto

```powershell
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
cargo build --locked --release -p kestrel-app
.\scripts\Release-Windows.ps1
```

Lo script di rilascio ripete le verifiche, prova la cattura e la scrittura UI Automation su una finestra Win32 di test, esegue l'autotest e confronta i file nello ZIP con gli originali. Produce `dist\kestrel.exe`, `dist\Kestrel-windows-x64.zip`, avvisi sulle dipendenze e `dist\SHA256SUMS.txt`. Richiede una sessione grafica. La CI Windows esegue i controlli di compilazione e i test senza provider.

Il comando separato `.\scripts\Test-GemRouter.ps1` usa la quota del profilo Freefall e richiede una voce italiana di Windows. Le sette prove remote usano immagini sintetiche, un desktop simulato e le frasi «Ciao» e «Chiudi Opera» generate localmente. Verificano un comando sia digitato sia pronunciato in Live senza eseguirlo. Non inviano il desktop o il microfono dell'utente.

I test facoltativi dell'interfaccia usano Node 20 o successivo e Chrome in un profilo temporaneo con IPC simulato. Nella cartella `tests\ui-synthetic` esegui `npm ci --ignore-scripts` e poi `npm test`. Per usare Edge imposta `$env:KESTREL_TEST_BROWSER = 'msedge'`. Le schermate di prova finiscono in `target\ui-synthetic\screenshots`.

Prima di una distribuzione pubblica verifica su macchine rappresentative l'installazione di WebView2, i permessi, i monitor con DPI diversi, le scorciatoie di emergenza, i dispositivi audio e Drive in una sessione dedicata con dati fittizi. Controlla la firma del pacchetto da distribuire e ripeti le verifiche se cambiano provider o modelli.

### Prove facoltative con il desktop interattivo

Questi comandi richiedono una sessione Windows libera. Attiva la finestra di test se Windows lo richiede. Durante Drive lascia fermi il mouse e la tastiera. Il primo test invia un clic e testo reale solo alla finestra figlia verificata. Il secondo invia eventi di prova marcati all'hook di Windows per Ctrl+Spazio e doppio Esc.

```powershell
cargo test --locked -p kestrel-platform --lib windows::fixture::drive_window -- --ignored --exact --nocapture
cargo test --locked -p kestrel-platform --lib windows::fixture::hotkeys -- --ignored --exact --nocapture
```

Per una prova con il modello scelto esegui `cargo run --locked -p kestrel-platform --example calibration`. Seleziona **Kestrel Calibration** come app privata in Kestrel, verifica la selezione sulla barra, passa a Drive e chiedi un clic sul pulsante VERIFICA. La finestra indica COMPLETATO e le coordinate relative dopo il clic. Rimuovi il limite di cattura solo quando vuoi tornare a condividere lo schermo.

## Licenza

Kestrel deriva da Freefall e adotta la licenza MIT. Vedi `LICENSE` e, nello ZIP, `THIRD-PARTY-NOTICES.txt` per le dipendenze.
