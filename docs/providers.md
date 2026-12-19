# Configuring model providers

Kestrel starts with cloud access disabled, an Ollama vision planner, local risk assessment and dictation off. **Dry-Run prevents desktop actions.** With cloud access enabled, a remote provider can still receive task text, screenshots, control labels and audio.

## Choose a planner

Open **Settings → Connection**. Choose a **Provider** and enter the **Vision model ID** exactly as the server lists it, for example `qwen2.5vl:7b` for Ollama. Select **Save** before testing. In **Models and voice**, use full `provider:model` names such as `ollama:qwen2.5vl:7b`. Each role supports up to eight comma-separated fallback models. When you enable **Use the advanced model instead of the primary model**, connection and vision tests also use the advanced model.

| Profile | Configuration | Authentication |
|---|---|---|
| Local | Start a vision model in Ollama, LM Studio or vLLM. The shortcuts use loopback ports 11434, 1234 and 8000 respectively, with API root `/v1`. The default is `ollama:qwen2.5vl:7b`. | Shortcuts send no API key. |
| OpenAI-compatible | Set **OpenAI-compatible base URL** for a custom API root, including a different local port. | Optional bearer key bound to that root. |
| OpenAI or OpenRouter | Select **OpenAI** for `api.openai.com/v1` or **OpenRouter** for `openrouter.ai/api/v1`. Choose a vision model supporting Chat Completions. | Required bearer key for the selected service. |
| Gemini | **Gemini / GemRouter** and **Google Gemini** share the Gemini API root, initially `generativelanguage.googleapis.com/v1beta`. Use **Gemini Computer Use** for native desktop tools. | Required `x-goog-api-key` header. |
| GemRouter | Select **Gemini / GemRouter** and set **Gemini / GemRouter base URL**, or import the Freefall GemRouter profile. | Uses the same Gemini header for HTTP and WebSocket requests. |

**Import GemRouter → Import and enable cloud** discards unsaved changes, enables cloud access, restricts remote hosts to the imported gateway, replaces the Gemini key and removes the saved OpenAI-compatible key. Kestrel preserves your saved interface language, spoken language and microphone selection. Configure the service manually to keep other settings.

The [imported profile](../crates/kestrel-brain/src/config.rs) starts with `gemini-3.5-flash-lite` for planning, grounding and dictation, `gemini-decision-2` for risk assessment and `gemini-4-live` for Live. The optional advanced planner starts with `gemini-4-helium`. Check availability with your provider.

## Reply language and dictation

**Interface language** defaults to **English**. Select **Italiano** and click **Save** to switch immediately. Kestrel asks the planner and Gemini Live to reply in the selected language unless you explicitly request another one.

Under **Models and voice → Transcription and Gemini Live**, set **Transcription model** to a supported `gemini:model` or `google:model` for push-to-talk dictation. Use `off` to disable dictation. **Spoken language** supplies a separate transcription hint. New profiles use `en`, and existing profiles retain their saved value. For example, use `it` to dictate in Italian while keeping English menus and replies. Leave the field blank to omit the hint. Select **Save** after editing.

## Live through GemRouter

The imported profile defaults to `gemini-live:gemini-4-live`. If your gateway exposes `gpt-realtime-2.1` through its Gemini Live bridge, select it as follows.

1. Keep the existing Gemini / GemRouter base URL and key. In **Models and voice → Transcription and Gemini Live**, enter `gemini-live:gpt-realtime-2.1` in **Live model**. Leave Live alternatives empty to test that model alone.
2. Select **Save**, stay in **Dry-Run** and choose a disposable private window. **Live** starts sharing microphone audio and images. Ask for a preview, then select **Stop**.
3. Check **Activity** for the selected route. If a gateway omits model metadata, Kestrel cannot independently verify the upstream model. Use the request ID to check gateway logs.

The Windows integration check succeeded with this alias using synthetic input. Availability depends on your gateway and account. The bridge handles upstream authentication and protocol translation. Kestrel sends the same native Gemini WebSocket setup and tools, including `close_browser` and input transcription in Drive. The change only affects Live. Planning, risk assessment and push-to-talk retain their own models.

Maintainers can run the optional remote checks with the Freefall GemRouter profile and a Windows Italian voice. This consumes quota. The environment override applies only to the Live checks and disables their model alternatives. It leaves the saved app settings unchanged.

```powershell
$previous = $env:KESTREL_TEST_LIVE_MODEL
try {
    $env:KESTREL_TEST_LIVE_MODEL = 'gpt-realtime-2.1'
    .\scripts\Test-GemRouter.ps1
} finally {
    $env:KESTREL_TEST_LIVE_MODEL = $previous
}
```

## Network and data boundaries

- For remote endpoints, turn on **Allow cloud services** and use HTTPS or WSS. **Allowed HTTPS hosts** accepts up to 64 comma-separated hostnames without schemes, ports or paths. A nonempty list restricts remote connections to exact matches. An empty list allows all otherwise eligible hosts.
- Enter the API root without credentials, query parameters or fragments. HTTP redirects are disabled. Windows DPAPI protects saved keys for the current account. Changing the bound root requires replacing or clearing its key.
- Each configured alternative may receive the same input. Review all roles before enabling cloud access. For local-only operation, leave cloud access off, set the risk model to `local` and transcription to `off`.

## API contracts

HTTP paths are relative to the selected API root. Both planner families use an independent 0–1000 grid on each axis, with the origin at top left. The center is always `500 500`, even on ultrawide displays. Kestrel maps the result back to physical desktop coordinates, including negative display origins. Accessibility IDs apply to the current observation only.

| Role | Request | Expected result |
|---|---|---|
| Catalog | `GET /models` | Gemini `models[].name` or OpenAI-compatible `data[].id` |
| OpenAI-compatible planner | `POST /chat/completions` with JPEG data URL, text and streaming disabled | Command lines in `choices[0].message.content` |
| Gemini planner | `POST /models/{id}:streamGenerateContent?alt=sse` with JPEG and conversation | One JSON event per SSE data line, text deltas and final `finishReason` of `STOP` |
| Computer Use and grounding | `POST /models/{id}:generateContent` with desktop tools and JPEG | Native function calls or command text. Grounding requires one `click X Y`. Robotics grounding uses SSE. |
| Dictation | `POST /models/{id}:generateContent` with inline mono PCM16 WAV at 16 kHz | Transcript or empty text for silence |
| Risk assessment | `POST /decisions` with task, proposed action, image and `questions.risk` | A single `answers.risk` score from 0 to 4. Kestrel divides by four. Failed remote assessment leaves risk unknown. |
| Gemini Live | For a `/v1beta` root, upgrade at `/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent` | Bidirectional JPEG, PCM16 input at 16 kHz, audio output at 24 kHz, transcription and tool calls |

Gemini inference requests carry `X-GemRouter-Task`, `X-GemRouter-Request-Id`, `X-GemRouter-Strict-Model` set to `true` and `X-GemRouter-Allow-Model-Fallback` set to `false`. Live also sends `X-GemRouter-Requested-Model` during the upgrade. Kestrel rejects conflicting requested or resolved model headers and server-side model substitution. Servers omitting routing metadata remain compatible. **Activity** then shows “model not reported”.

## Troubleshooting

1. **Test connection** reads the catalog without a screenshot. **Test vision** sends a synthetic image to the active planner alone and may consume quota. If only the latter fails, check image support, the model ID and the response format.
2. **401 or 403** — Check the key, bound root and model permissions. Authentication failures, explicit safety blocks and routing mismatches stop retries. On **429 or 503**, check capacity and the alternatives configured in Kestrel.
3. **Live disconnects** — Verify WebSocket upgrades, native audio support and tool passthrough. Kestrel can try another Live model only before `setupComplete`. For silence, use **Models and voice → Test microphone** before saving the device. Check **Play Live voice replies** for audio playback.
4. **Live cannot find a control** — Name the exact visible label. A unique matching label can resolve locally. Duplicate labels require disambiguation. When Live needs the grounding provider, it waits up to 15 seconds for the configured chain.
5. **Drive reports invalid command syntax** — A malformed response can trigger one fresh planning request, which may consume quota. No command from the malformed response runs. Check that the selected model returns Kestrel command lines or supported native tools.
