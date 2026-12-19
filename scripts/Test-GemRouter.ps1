#Requires -Version 7.0
<#
.SYNOPSIS
Esegue i test remoti di Kestrel usando la quota del profilo GemRouter.
.DESCRIPTION
L'esecuzione di questo script autorizza le richieste a GemRouter per questa prova.
Le immagini, le azioni sul desktop simulato e la voce sono sintetiche.
Non acquisisce schermo o microfono e non invia comandi a Windows.
È necessaria una voce italiana di Windows. Rust legge il profilo GemRouter
dalla cartella %USERPROFILE%\.config\freefall-gemrouter.
#>
[CmdletBinding()]
param()

if (-not $IsWindows) {
    throw 'Questi test richiedono Windows con sintesi vocale italiana.'
}
if ($MyInvocation.InvocationName -eq '.') {
    throw 'Esegui direttamente lo script per autorizzare i test remoti.'
}
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false

function New-KestrelSyntheticSpeech {
    param([string] $Text)
    Add-Type -AssemblyName System.Speech
    $voice = [System.Speech.Synthesis.SpeechSynthesizer]::new()
    try {
        $voice.SelectVoiceByHints(
            [System.Speech.Synthesis.VoiceGender]::NotSet,
            [System.Speech.Synthesis.VoiceAge]::NotSet,
            0, [cultureinfo]::GetCultureInfo('it-IT')
        )
        if ($voice.Voice.Culture.TwoLetterISOLanguageName -ne 'it') {
            throw 'Installa una voce italiana nelle impostazioni vocali di Windows.'
        }
        $format = [System.Speech.AudioFormat.SpeechAudioFormatInfo]::new(
            16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,
            [System.Speech.AudioFormat.AudioChannel]::Mono
        )
        # Alcune voci aggiungono una lunga pausa. Il test Rust aggiunge il
        # silenzio necessario dopo la decodifica del PCM mono a 16 kHz.
        foreach ($rate in 1..4) {
            $stream = [System.IO.MemoryStream]::new()
            try {
                $voice.Rate = $rate
                $voice.SetOutputToAudioStream($stream, $format)
                $voice.Speak($Text)
                $audio = $stream.ToArray()
            } finally {
                $stream.Dispose()
            }
            $length = $audio.Length
            while ($length -ge 2 -and $audio[$length - 1] -eq 0 -and $audio[$length - 2] -eq 0) {
                $length -= 2
            }
            if ($length -eq 0) { throw 'La sintesi vocale ha prodotto solo silenzio.' }
            # Windows limita ogni variabile di ambiente a 32.767 caratteri.
            if ($length -le 24570) {
                return [Convert]::ToBase64String($audio, 0, $length)
            }
        }
        throw 'Il campione di voce sintetica è troppo lungo.'
    } finally {
        $voice.Dispose()
    }
}

$previousConsent = $env:KESTREL_TEST_GEMROUTER
$previousAudio = $env:KESTREL_TEST_CIAO_PCM16_BASE64
$previousBrowser = $env:KESTREL_TEST_BROWSER_PCM16_BASE64
Push-Location -LiteralPath (Split-Path -Parent $PSScriptRoot)
try {
    $env:KESTREL_TEST_CIAO_PCM16_BASE64 = New-KestrelSyntheticSpeech 'Ciao'
    $env:KESTREL_TEST_BROWSER_PCM16_BASE64 = New-KestrelSyntheticSpeech 'Chiudi Opera.'
    $env:KESTREL_TEST_GEMROUTER = '1'
    $null = New-Item -ItemType Directory -Path 'target' -Force
    $log = Join-Path (Get-Location).Path 'target\gemrouter-e2e.log'
    Write-Host 'Prova remota GemRouter con dati sintetici. Le richieste consumano quota.'
    cargo test --locked -p kestrel-brain --lib gemrouter_ -- --ignored --nocapture --test-threads=1 2>&1 |
        Tee-Object -FilePath $log
    $code = $LASTEXITCODE
    if ($code -ne 0) {
        throw "Cargo ha restituito il codice $code. Consulta $log"
    }
    foreach ($test in 'vision', 'simulated_drive', 'risk', 'speech', 'live_setup', 'live_action', 'spoken_action') {
        if (-not (Select-String -LiteralPath $log -SimpleMatch "::gemrouter_$test " -Quiet)) {
            throw "Prova gemrouter_$test mancante. Consulta $log"
        }
    }
    if (-not (Select-String -LiteralPath $log -Pattern 'PCM bytes received [1-9][0-9]+, transcript present true, recognized red true' -Quiet)) {
        throw "Live non ha restituito sia audio sia il colore corretto. Consulta $log"
    }
    Write-Host "Prove completate. Risultati in $log"
} finally {
    $env:KESTREL_TEST_GEMROUTER = $previousConsent
    $env:KESTREL_TEST_CIAO_PCM16_BASE64 = $previousAudio
    $env:KESTREL_TEST_BROWSER_PCM16_BASE64 = $previousBrowser
    Pop-Location
}
