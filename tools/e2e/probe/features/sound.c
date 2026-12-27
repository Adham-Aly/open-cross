/* Sound: lists devices, then plays 300 ms of silence through each interface and checks that time passes.
 * Recording devices are only listed: opening one could ask the user for the microphone. */
#define INITGUID
#define COBJMACROS
#include <windows.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <dsound.h>
#include <functiondiscoverykeys_devpkey.h>
#include <mmsystem.h>
#include <stdio.h>
#include <xaudio2.h>
static void list(IMMDeviceEnumerator *e, EDataFlow flow, const char *what)
{
    IMMDeviceCollection *c; UINT n = 0;
    HRESULT hr = IMMDeviceEnumerator_EnumAudioEndpoints(e, flow, DEVICE_STATE_ACTIVE, &c);
    if (!hr) IMMDeviceCollection_GetCount(c, &n);
    printf("%s devices: hr=%08lx count=%u\n", what, hr, n); /* names stay private */
}
static void wasapi(IMMDeviceEnumerator *e)
{
    IMMDevice *d; IAudioClient *c; IAudioRenderClient *r; IAudioClock *k; WAVEFORMATEX *f; UINT32 frames; BYTE *p; UINT64 pos = 0, freq = 1;
    HRESULT hr = IMMDeviceEnumerator_GetDefaultAudioEndpoint(e, eRender, eConsole, &d);
    if (hr) { printf("wasapi: no default output %08lx\n", hr); return; }
    hr = IMMDevice_Activate(d, &IID_IAudioClient, CLSCTX_ALL, 0, (void **)&c);
    if (!hr) hr = IAudioClient_GetMixFormat(c, &f);
    if (!hr) hr = IAudioClient_Initialize(c, AUDCLNT_SHAREMODE_SHARED, 0, 5000000, 0, f, 0);
    if (!hr) hr = IAudioClient_GetBufferSize(c, &frames);
    if (!hr) hr = IAudioClient_GetService(c, &IID_IAudioRenderClient, (void **)&r);
    if (!hr) hr = IAudioClient_GetService(c, &IID_IAudioClock, (void **)&k);
    if (!hr) hr = IAudioRenderClient_GetBuffer(r, frames, &p);
    if (!hr) hr = IAudioRenderClient_ReleaseBuffer(r, frames, AUDCLNT_BUFFERFLAGS_SILENT);
    if (!hr) hr = IAudioClient_Start(c);
    if (hr) { printf("wasapi: failed %08lx\n", hr); return; }
    Sleep(300); IAudioClock_GetFrequency(k, &freq); IAudioClock_GetPosition(k, &pos, 0); IAudioClient_Stop(c);
    printf("wasapi: %lu Hz %u channels, played %.0f of 300 ms\n", f->nSamplesPerSec, f->nChannels, 1000.0 * pos / freq);
}
static const WAVEFORMATEX fmt = {WAVE_FORMAT_PCM, 2, 44100, 176400, 4, 16, 0};
static BYTE silence[176400 / 2];
static void waveout(void)
{
    HWAVEOUT w; WAVEHDR h = {(char *)silence, sizeof silence}; MMTIME t = {TIME_SAMPLES};
    MMRESULT r = waveOutOpen(&w, WAVE_MAPPER, &fmt, 0, 0, 0);
    if (r) { printf("winmm: %u devices, waveOutOpen failed %u\n", waveOutGetNumDevs(), r); return; }
    waveOutPrepareHeader(w, &h, sizeof h); waveOutWrite(w, &h, sizeof h); Sleep(300); waveOutGetPosition(w, &t, sizeof t);
    printf("winmm: %u devices, played %lu of 13230 samples\n", waveOutGetNumDevs(), t.u.sample); waveOutReset(w); waveOutClose(w);
}
static void dsound(void)
{
    IDirectSound8 *d; IDirectSoundBuffer *b; DWORD pos = 0;
    HRESULT hr = DirectSoundCreate8(0, &d, 0);
    if (!hr) hr = IDirectSound8_SetCooperativeLevel(d, GetDesktopWindow(), DSSCL_PRIORITY);
    DSBUFFERDESC s = {sizeof s, DSBCAPS_GLOBALFOCUS, sizeof silence, 0, (WAVEFORMATEX *)&fmt};
    if (!hr) hr = IDirectSound8_CreateSoundBuffer(d, &s, &b, 0);
    if (!hr) hr = IDirectSoundBuffer_Play(b, 0, 0, 0);
    if (!hr) { Sleep(300); hr = IDirectSoundBuffer_GetCurrentPosition(b, &pos, 0); }
    printf("dsound: hr=%08lx position %lu of 52920 bytes\n", hr, pos);
}
static void xaudio(const char *dll)
{
    HMODULE m = LoadLibraryA(dll); HRESULT(WINAPI * create)(IXAudio2 **, UINT32, UINT32) = m ? (void *)GetProcAddress(m, "XAudio2Create") : NULL;
    IXAudio2 *x; IXAudio2MasteringVoice *mv; IXAudio2SourceVoice *sv; XAUDIO2_VOICE_STATE st = {0}; XAUDIO2_BUFFER b = {0};
    if (!create) { printf("%s: missing\n", dll); return; }
    HRESULT hr = create(&x, 0, 1);
    if (!hr) hr = IXAudio2_CreateMasteringVoice(x, &mv, 0, 0, 0, 0, 0, AudioCategory_GameEffects);
    if (!hr) hr = IXAudio2_CreateSourceVoice(x, &sv, &fmt, 0, 2.0f, 0, 0, 0);
    b.AudioBytes = sizeof silence; b.pAudioData = silence;
    if (!hr) hr = IXAudio2SourceVoice_SubmitSourceBuffer(sv, &b, 0);
    if (!hr) hr = IXAudio2SourceVoice_Start(sv, 0, 0);
    if (!hr) { Sleep(300); IXAudio2SourceVoice_GetState(sv, &st, 0); }
    printf("%s: hr=%08lx played %llu of 13230 samples\n", dll, hr, st.SamplesPlayed);
}
static void xaudio27(void)
{
    /* 2.7 is a COM class with another interface; that it can be created is enough here. */
    static const GUID cls = {0x5a508685, 0xa254, 0x4fba, {0x9b, 0x82, 0x9a, 0x24, 0xb0, 0x03, 0x06, 0xaf}};
    static const GUID iid = {0x8bcf1f58, 0x9fe7, 0x4583, {0x8a, 0xc6, 0xe2, 0xad, 0xc4, 0x65, 0xc8, 0xbb}};
    IUnknown *u; printf("xaudio2_7 (COM): %08lx\n", CoCreateInstance(&cls, 0, CLSCTX_INPROC_SERVER, &iid, (void **)&u));
}
int main(void)
{
    IMMDeviceEnumerator *e; CoInitializeEx(0, COINIT_MULTITHREADED);
    HRESULT hr = CoCreateInstance(&CLSID_MMDeviceEnumerator, 0, CLSCTX_ALL, &IID_IMMDeviceEnumerator, (void **)&e);
    if (hr) { printf("no device enumerator %08lx\n", hr); return 1; }
    list(e, eRender, "output"); list(e, eCapture, "recording"); printf("winmm recording devices: %u\n", waveInGetNumDevs());
    wasapi(e); waveout(); dsound(); xaudio("xaudio2_9.dll"); xaudio("xaudio2_8.dll"); xaudio27();
    return 0;
}
