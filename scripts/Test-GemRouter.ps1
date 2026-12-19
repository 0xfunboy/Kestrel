#Requires -Version 7.0
<#
.SYNOPSIS
Runs Kestrel's remote tests using the GemRouter profile's quota.
.DESCRIPTION
Running this script authorizes requests to GemRouter for this test run.
The tests use synthetic images, simulated desktop actions and synthesized
speech. They do not capture the screen, record the microphone or send
desktop commands to Windows. An Italian Windows voice is required.
The Rust tests read the GemRouter profile from
%USERPROFILE%\.config\freefall-gemrouter.
#>
[CmdletBinding()]
param()

if (-not $IsWindows) {
    throw 'These tests require Windows with Italian speech synthesis.'
}
if ($MyInvocation.InvocationName -eq '.') {
    throw 'Run this script directly to authorize the remote tests.'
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
            throw 'Install an Italian voice in Windows speech settings.'
        }
        $format = [System.Speech.AudioFormat.SpeechAudioFormatInfo]::new(
            16000, [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,
            [System.Speech.AudioFormat.AudioChannel]::Mono
        )
        # Some voices add a long pause. The Rust test adds the necessary
        # silence after decoding the 16 kHz mono PCM samples.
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
            if ($length -eq 0) { throw 'Speech synthesis produced only silence.' }
            # Windows limits each environment variable to 32,767 characters.
            if ($length -le 24570) {
                return [Convert]::ToBase64String($audio, 0, $length)
            }
        }
        throw 'The synthesized speech sample is too long.'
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
    Write-Host 'Running remote GemRouter tests with synthetic data. Requests count toward your quota.'
    cargo test --locked -p kestrel-brain --lib gemrouter_ -- --ignored --nocapture --test-threads=1 2>&1 |
        Tee-Object -FilePath $log
    $code = $LASTEXITCODE
    if ($code -ne 0) {
        throw "Cargo exited with code $code. See $log"
    }
    foreach ($test in 'languages', 'vision', 'simulated_drive', 'risk', 'speech', 'live_setup', 'live_action', 'spoken_action') {
        if (-not (Select-String -LiteralPath $log -SimpleMatch "::gemrouter_$test " -Quiet)) {
            throw "Missing test gemrouter_$test. See $log"
        }
    }
    if (-not (Select-String -LiteralPath $log -Pattern 'PCM bytes received [1-9][0-9]+, transcript present true, recognized red true' -Quiet)) {
        throw "Expected Live audio and a transcript identifying the correct color. See $log"
    }
    Write-Host "Tests complete. Results saved to $log"
} finally {
    $env:KESTREL_TEST_GEMROUTER = $previousConsent
    $env:KESTREL_TEST_CIAO_PCM16_BASE64 = $previousAudio
    $env:KESTREL_TEST_BROWSER_PCM16_BASE64 = $previousBrowser
    Pop-Location
}
