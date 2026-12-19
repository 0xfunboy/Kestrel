# Kestrel per Windows

Kestrel è un assistente desktop open source per Windows x64. Puoi chiedere indicazioni sullo schermo, simulare un'attività o attivare Drive Auto. Il motore e l'interfaccia sono scritti in Rust. La barra e le impostazioni usano egui con il renderer Glow. Il menu nell'area di notifica e le indicazioni sovrapposte allo schermo usano le API native di Windows. Le implementazioni macOS e Linux sono incomplete.

[Manuale in inglese](../README.md) · [Provider](providers.md) · [Sicurezza](../SECURITY.md)

![Barra di Kestrel con Drive Auto](assets/hud-drive.png)

## Primo avvio

1. Estrai lo ZIP. Esegui **kestrel.exe** nella normale sessione Windows, senza privilegi amministrativi. Serve un driver grafico con supporto OpenGL funzionante. L'app è portatile e la build locale è priva di firma Authenticode.
2. Kestrel si apre in inglese per impostazione predefinita. Apri **Settings** dall'ingranaggio sulla barra o dal menu nell'area di notifica. In alto a sinistra, sotto **Interface language**, scegli **Italiano** e premi **Save**. La barra, le impostazioni e il menu cambiano subito lingua, senza riavvio.
3. In **Connessione** scegli un **Servizio**, inserisci l'**ID del modello visivo** disponibile sul server e premi **Salva**.
4. Usa **Test connessione** per leggere il catalogo. Per cambiare modello selezionalo nell'elenco, premi **Usa modello** e salva di nuovo. Con **Prova visiva** Kestrel invia al modello attivo un'immagine di esempio e verifica se individua il rettangolo rosso. La prova può consumare quota e non acquisisce il desktop.
5. Prepara una finestra di prova senza dati personali. In **Schermo e privacy → App privata** selezionala e scegli **Imposta app**. Prova in **Dry-Run** con «Descrivi la finestra e indica il prossimo passo». Poi prova **Guida** con «Indicami dove dovrei cliccare per aprire il menu File».

### Lingua dell'interfaccia, delle risposte e della dettatura

La scelta in **Lingua dell’interfaccia** indica anche al modello di pianificazione e a Gemini Live in quale lingua rispondere. Puoi chiedere esplicitamente una risposta in un'altra lingua. Per tornare ai menu in inglese seleziona **English** e premi **Salva**.

La dettatura con **Ctrl+Spazio** usa un suggerimento separato. In **Modelli e voce → Trascrizione e Gemini Live** imposta **Lingua della voce** su `it` se detti in italiano. Puoi farlo anche se preferisci i menu e le risposte in inglese. I nuovi profili usano `en`. L'aggiornamento e il cambio della lingua dell'interfaccia mantengono il valore già salvato. Lascia vuoto il campo per omettere il suggerimento.

Per attivare la dettatura, inserisci in **Modello di trascrizione** un modello compatibile nel formato `gemini:modello` o `google:modello`, poi premi **Salva**. Il valore `off` la disattiva. Per ascoltare le risposte di Gemini Live abilita **Riproduci le risposte vocali Live**.

### GemRouter da Freefall

In **Connessione** scegli **Importa GemRouter** e leggi la conferma. **Importa e abilita cloud** scarta le modifiche in corso, sostituisce le impostazioni e la chiave Gemini, elimina la chiave compatibile con OpenAI e abilita il cloud solo per l'host importato. Restano le preferenze già salvate per la lingua dell'interfaccia, la lingua della voce e il microfono.

L'importazione legge esclusivamente i parametri `GEMINI_API_KEY` e `FREEFALL_GEMINI_BASE_URL` dal file `%USERPROFILE%\.config\freefall-gemrouter\.env.gemrouter`. Il profilo originale resta invariato. Controlla l'host e i modelli prima di condividere contenuti reali.

Il profilo configura pianificazione, alternative, localizzazione degli elementi, valutazione del rischio, trascrizione e Live. Se vuoi conservare altre impostazioni o chiavi, configura manualmente **Gemini / GemRouter** e i modelli desiderati.

Il profilo importato usa `gemini-live:gemini-4-live`. Se il tuo gateway supporta anche GPT Realtime, apri **Modelli e voce → Trascrizione e Gemini Live** e inserisci `gemini-live:gpt-realtime-2.1` in **Modello Live**. Mantieni l'indirizzo e la chiave di GemRouter. Per provare solo questo modello, svuota le alternative Live, salva e avvia **Live** in **Dry-Run** su una finestra di prova. Al termine premi **Stop** e controlla **Attività**.

Questa opzione ha superato una prova su Windows con dati sintetici. GemRouter gestisce le credenziali verso il servizio a monte e la conversione del protocollo. Kestrel continua a usare gli strumenti e il collegamento Gemini Live. La scelta non modifica il pianificatore, la dettatura o il valutatore del rischio.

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
| **Guida** | Mostra indicazioni sullo schermo. Per cancellarle usa **Rimuovi indicazioni**. |
| **Background** | Richiede un'app privata. Usa i controlli accessibili tramite Windows UI Automation. Un campo modificato tramite `ValuePattern` viene sostituito per intero. I controlli incompatibili vengono rifiutati. |
| **Drive Auto** | Usa subito il mouse e la tastiera reali per le azioni ordinarie. Convalida il bersaglio prima di agire. Tab e Invio richiedono comandi separati. |

- **Drive Auto** esegue le azioni ordinarie senza conferma. Chiede conferma per quelle sensibili, quando manca una stima richiesta o se il rischio raggiunge la soglia impostata. Dal 75% in su la conferma è sempre necessaria. Anche i comandi vocali privi di trascrizione possono richiedere conferma. Il valutatore locale usa parole chiave e può sbagliare. **Background** chiede sempre conferma.
- Se la scorciatoia per le azioni ordinarie è attiva e non hai selezionato un'app privata, una richiesta esatta come «Apri la Calcolatrice» può aprire direttamente Calcolatrice, Blocco note, Paint o Esplora file. L'apertura avviene in locale. Per un comando dettato resta necessaria la trascrizione.
- Sullo schermo intero Kestrel può identificare le icone visibili del desktop tramite Windows UI Automation. Indica il nome esatto e lascia libera l'icona. Kestrel ricontrolla il bersaglio prima di attivarlo. In Live, più elementi con la stessa etichetta richiedono una precisazione.
- Per ogni schermata il pianificatore esegue al massimo un'azione. Se la sintassi della risposta è errata, in Drive scarta tutti i comandi di quella risposta e può riprovare una volta con una nuova schermata entro il limite di passi. La richiesta aggiuntiva può consumare quota.
- Prima di scegliere **Approva una volta** verifica app, destinazione, testo ed effetto. Se il comando è lungo, scorri i dettagli fino in fondo per abilitare il pulsante. **Rifiuta**, **Esc** nella finestra di conferma o la scadenza di 60 secondi bloccano l'azione. Dopo un'azione il pianificatore acquisisce una nuova immagine per verificarne l'effetto.
- In Drive un comando diretto come «Chiudi Opera» identifica un’unica finestra visibile sullo schermo selezionato o nel processo privato. Funziona anche con Chrome, Edge, Firefox e Brave. Kestrel invia una sola richiesta di chiusura a Windows e verifica l'esito. Lascia all'utente eventuali finestre di salvataggio. Con testo o dettatura il comando riconosciuto evita la pianificazione visiva. In Live la voce richiede lo strumento corrispondente e la conferma se la trascrizione è incerta.
- **Stop**, il menu dell'area di notifica o **Esc due volte entro 900 ms** interrompono l'attività. La scorciatoia richiede il monitor globale. Se il monitor manca, Drive e Background restano disabilitati. Stop non annulla azioni già eseguite o dati già inviati.
- Durante l'esecuzione di Drive, un clic, lo scorrimento o la digitazione in un'altra app possono restituirti il controllo. Muovere il puntatore da solo non interrompe l'attività.
- Per dettare tieni premuto il microfono oppure **Ctrl+Spazio** e rilascia per inviare. Il limite è di 60 secondi. La trascrizione parte disattivata nel profilo locale. Controlla **Modelli e voce** per configurarla.
- **Live** avvia una sessione con microfono e immagini aggiornate, anche quando si digita. Per chiuderla premi di nuovo **Live** o **Stop**. La riproduzione vocale è configurabile.
- Il salvataggio delle impostazioni e il cambio di app privata riportano la modalità a Dry-Run. Per terminare il processo usa **Esci da Kestrel** nell'area di notifica.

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
| La barra non si apre | Verifica che il driver grafico supporti OpenGL nella sessione Windows in uso. Esegui l'autotest locale. |
| Mancano i tasti globali o l'acquisizione è bloccata | Leggi **Attività** e riavvia l'app nella sessione interattiva. |
| Finestra assente, cambiata o coperta | Ripristina la finestra, chiudi eventuali finestre sovrapposte, aggiorna l'elenco e seleziona di nuovo l'app. |
| Le indicazioni appaiono sul monitor sbagliato | In **Schermo e privacy** scegli il monitor della finestra e salva. |
| Le icone sono piccole o il monitor è ultrawide | Prova **Guida** indicando il nome esatto. I nuovi profili usano **Lato massimo** a 1920 px, i profili esistenti conservano la risoluzione salvata. Puoi arrivare fino a 2048 px per la pianificazione. Aumentando la risoluzione invii più dettagli al modello. Il video Live resta limitato a 1024 px. |

L'autotest locale disegna la barra, una conferma e le impostazioni con dati sintetici, verifica il passaggio all'italiano e controlla la protezione delle finestre dalla cattura. Richiede una sessione grafica. Non carica il profilo personale, non acquisisce il desktop e non usa modelli o microfono. Da PowerShell nella cartella estratta esegui

```powershell
$test = Start-Process -FilePath .\kestrel.exe -ArgumentList --self-test -WindowStyle Hidden -PassThru -Wait
$test.ExitCode
```

Il codice `0` indica successo. In caso di errore verifica il driver grafico e la sessione Windows prima di provare azioni reali. Il mirino indica la posizione fisica del cursore. Durante una conferma diventa dorato e rimane sul bersaglio proposto mentre sposti il mouse per approvare.

## Sviluppo e rilascio

Nel repository usa Rust stabile per `x86_64-pc-windows-msvc`, Visual Studio Build Tools con C++, Windows SDK e PowerShell 7. Dalla radice del progetto

```powershell
cargo fmt --all -- --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
cargo build --locked --release -p kestrel-app
.\scripts\Release-Windows.ps1
```

Lo script di rilascio ripete le verifiche, prova la cattura e la scrittura UI Automation su una finestra Win32 di test, esegue l'autotest e confronta i file nello ZIP con gli originali. Produce `dist\kestrel.exe`, `dist\Kestrel-windows-x64.zip`, avvisi sulle dipendenze e `dist\SHA256SUMS.txt`. Richiede una sessione grafica. La CI Windows esegue i controlli di compilazione e i test senza provider.

Il comando separato `.\scripts\Test-GemRouter.ps1` usa la quota del profilo Freefall e richiede una voce italiana di Windows. Le prove remote usano immagini sintetiche, un desktop simulato e le frasi «Ciao» e «Chiudi Opera» generate localmente. Verificano un comando sia digitato sia pronunciato in Live senza eseguirlo. Non inviano il desktop o il microfono dell'utente. Per provare un modello Live specifico segui le [istruzioni per GemRouter](providers.md#live-through-gemrouter).

Prima di una distribuzione pubblica verifica su macchine rappresentative il supporto OpenGL, i permessi, i monitor con DPI diversi, le scorciatoie di emergenza, i dispositivi audio e Drive in una sessione dedicata con dati fittizi. Controlla la firma del pacchetto da distribuire e ripeti le verifiche se cambiano provider o modelli.

### Prove facoltative con il desktop interattivo

Questi comandi richiedono una sessione Windows libera. Attiva la finestra di test se Windows lo richiede. Durante Drive lascia fermi il mouse e la tastiera. Il primo test invia un clic e testo reale solo alla finestra figlia verificata. Il secondo invia eventi di prova marcati all'hook di Windows per Ctrl+Spazio e doppio Esc.

```powershell
cargo test --locked -p kestrel-platform --lib windows::fixture::drive_window -- --ignored --exact --nocapture
cargo test --locked -p kestrel-platform --lib windows::fixture::hotkeys -- --ignored --exact --nocapture
```

### Calibrazione

Per una prova con il modello scelto apri un secondo terminale nella radice del progetto. Avvia la finestra di prova con il pulsante in italiano.

```powershell
cargo run --locked -p kestrel-platform --example calibration -- --lang=it
```

In **Schermo e privacy → App privata** scegli **Kestrel Calibration** e premi **Imposta app**. Se la finestra manca, usa **Aggiorna elenco**. Controlla che la barra mostri `calibration.exe` e lascia visibile la finestra di prova.

| Modalità | Richiesta | Risultato atteso |
| --- | --- | --- |
| **Guida** | «Indicami il centro di VERIFICA.» | Il mirino indica il pulsante. |
| **Dry-Run** | «Simula un clic su VERIFICA.» | Il pulsante rimane invariato. |
| **Drive Auto** | «Fai un solo clic su VERIFICA. Fermati quando leggi COMPLETATO.» | Il pulsante mostra COMPLETATO. Il titolo della finestra riporta le coordinate relative. |

La finestra si chiude dopo otto minuti. La sua lingua è indipendente da quella di Kestrel. Se ometti `-- --lang=it`, le diciture sono **VERIFY** e **COMPLETED**. Usa **Rimuovi limite** solo quando vuoi tornare a condividere lo schermo.

## Licenza

Kestrel deriva da Freefall e adotta la licenza MIT. Vedi `LICENSE` e, nello ZIP, `THIRD-PARTY-NOTICES.txt` per le dipendenze.
