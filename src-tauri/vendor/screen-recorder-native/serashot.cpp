#include "RecordingManager.h"
#include <condition_variable>
#include <mutex>
#include <memory>
#include <string>
#include <vector>
#include <thread>
#include <atomic>
extern std::atomic<int> serashot_finalize_stage;

namespace {
std::unique_ptr<RecordingManager> recorder;
std::mutex state_mutex;
std::condition_variable state_changed;
bool finished = false;
bool succeeded = false;
bool started = false;
std::wstring failure;
std::mutex outline_mutex;
std::condition_variable outline_changed;
std::thread outline_thread;
HWND outline_window = nullptr;
int outline_status = 0;

LRESULT CALLBACK outline_proc(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
    if (message == WM_NCHITTEST) return HTTRANSPARENT;
    if (message == WM_PAINT) { PAINTSTRUCT paint; HDC dc = BeginPaint(window, &paint); HBRUSH brush = CreateSolidBrush(RGB(200, 240, 92)); FillRect(dc, &paint.rcPaint, brush); DeleteObject(brush); EndPaint(window, &paint); return 0; }
    if (message == WM_DESTROY) { PostQuitMessage(0); return 0; }
    return DefWindowProcW(window, message, wparam, lparam);
}

void __stdcall complete(std::wstring, nlohmann::fifo_map<std::wstring, int>) {
    std::lock_guard lock(state_mutex); succeeded = true; finished = true; state_changed.notify_all();
}
void __stdcall failed(std::wstring error, std::wstring) {
    std::lock_guard lock(state_mutex); failure = std::move(error); succeeded = false; finished = true; state_changed.notify_all();
}
void __stdcall status_changed(int status) {
    if (status == STATUS_RECORDING) { std::lock_guard lock(state_mutex); started = true; state_changed.notify_all(); }
}
}

extern "C" int serashot_outline_start(int x, int y, int width, int height) {
    if (width < 2 || height < 2 || outline_thread.joinable()) return -1;
    using VersionFn = LONG(WINAPI*)(OSVERSIONINFOW*);
    auto getVersion = reinterpret_cast<VersionFn>(GetProcAddress(GetModuleHandleW(L"ntdll.dll"), "RtlGetVersion"));
    OSVERSIONINFOW version{}; version.dwOSVersionInfoSize = sizeof(version);
    if (!getVersion || getVersion(&version) != 0 || version.dwBuildNumber < 19041) return -2;
    outline_status = 0;
    try {
        outline_thread = std::thread([=] {
            auto instance = GetModuleHandleW(nullptr);
            WNDCLASSW wc{}; wc.lpfnWndProc=outline_proc; wc.hInstance=instance; wc.lpszClassName=L"SerashotRecordingOutline";
            if (!RegisterClassW(&wc) && GetLastError()!=ERROR_CLASS_ALREADY_EXISTS) {std::lock_guard lock(outline_mutex);outline_status=-3;outline_changed.notify_all();return;}
            HWND window=CreateWindowExW(WS_EX_LAYERED|WS_EX_TRANSPARENT|WS_EX_TOPMOST|WS_EX_TOOLWINDOW|WS_EX_NOACTIVATE,wc.lpszClassName,L"",WS_POPUP,x,y,width,height,nullptr,nullptr,instance,nullptr);
            if (!window) {std::lock_guard lock(outline_mutex);outline_status=-4;outline_changed.notify_all();return;}
            HRGN outer=CreateRectRgn(0,0,width,height);
            if (width>6 && height>6) {HRGN inner=CreateRectRgn(3,3,width-3,height-3);CombineRgn(outer,outer,inner,RGN_DIFF);DeleteObject(inner);}
            DWORD affinity=0;
            bool regionOk=outer && SetWindowRgn(window,outer,FALSE);
            if (outer && !regionOk) DeleteObject(outer);
            bool ok=regionOk && SetLayeredWindowAttributes(window,0,255,LWA_ALPHA) && SetWindowDisplayAffinity(window,0x11) && GetWindowDisplayAffinity(window,&affinity) && affinity==0x11;
            if (!ok) {DestroyWindow(window);std::lock_guard lock(outline_mutex);outline_status=-5;outline_changed.notify_all();return;}
            ShowWindow(window,SW_SHOWNOACTIVATE); UpdateWindow(window);
            {std::lock_guard lock(outline_mutex);outline_window=window;outline_status=1;outline_changed.notify_all();}
            MSG message;while(GetMessageW(&message,nullptr,0,0)>0){TranslateMessage(&message);DispatchMessageW(&message);}
            {std::lock_guard lock(outline_mutex);outline_window=nullptr;}
        });
        std::unique_lock lock(outline_mutex);outline_changed.wait(lock,[]{return outline_status!=0;});int result=outline_status;lock.unlock();
        if(result!=1){outline_thread.join();return result;}return 0;
    } catch (...) {if(outline_thread.joinable())outline_thread.join();return -6;}
}

extern "C" void serashot_outline_stop() {
    {std::unique_lock lock(outline_mutex);if(outline_thread.joinable()&&outline_status==0)outline_changed.wait(lock,[]{return outline_status!=0;});if(outline_window)PostMessageW(outline_window,WM_CLOSE,0,0);}
    if(outline_thread.joinable())outline_thread.join();
}

extern "C" int serashot_outline_visible() {
    std::lock_guard lock(outline_mutex);
    return outline_window && IsWindowVisible(outline_window);
}

extern "C" int serashot_record_start(const wchar_t* path, int x, int y, int width, int height, int monitor_left, int monitor_top, unsigned int fps, unsigned int quality, int include_audio) {
    if (recorder || !path || width < 2 || height < 2) return -1;
    MONITORINFOEXW monitor{}; monitor.cbSize = sizeof(monitor);
    POINT origin{monitor_left + x, monitor_top + y};
    HMONITOR selected = MonitorFromPoint(origin, MONITOR_DEFAULTTONULL);
    if (!selected || !GetMonitorInfoW(selected, &monitor) || monitor.rcMonitor.left != monitor_left || monitor.rcMonitor.top != monitor_top || x < 0 || y < 0 || static_cast<long long>(x) + width > static_cast<long long>(monitor.rcMonitor.right) - monitor.rcMonitor.left || static_cast<long long>(y) + height > static_cast<long long>(monitor.rcMonitor.bottom) - monitor.rcMonitor.top) return -2;
    try {
        { std::lock_guard lock(state_mutex); finished = false; succeeded = false; started = false; failure.clear(); serashot_finalize_stage = 0; }
        auto next = std::make_unique<RecordingManager>();
        next->RecordingCompleteCallback = complete;
        next->RecordingFailedCallback = failed;
        next->RecordingStatusChangedCallback = status_changed;
        RECORDING_SOURCE source;
        source.Type = RecordingSourceType::Display;
        source.SourcePath = monitor.szDevice;
        source.SourceApi = RecordingSourceApi::DesktopDuplication;
        source.SourceRect = RECT{x, y, x + width, y + height};
        source.Position = POINT{0, 0};
        std::vector<RECORDING_SOURCE> sources{source};
        next->SetRecordingSources(sources);
        auto audio = new AUDIO_OPTIONS();
        audio->SetAudioEnabled(include_audio != 0);
        if (include_audio) {
            std::vector<AUDIO_SOURCE> devices{AUDIO_SOURCE(L"system", AudioClientKind::EndpointLoopback)};
            audio->SetAudioSources(devices);
        }
        next->SetAudioOptions(audio);
        next->GetEncoderOptions()->SetVideoFps(fps);
        next->GetEncoderOptions()->SetVideoQuality(quality);
        // Some hardware encoders start successfully but never finish the MP4.
        // Prefer Media Foundation's software encoder for a predictable default.
        next->GetEncoderOptions()->SetHardwareEncodingEnabled(false);
        next->GetEncoderOptions()->SetFixedFramerate(true);
        HRESULT result = next->BeginRecording(path);
        if (FAILED(result)) return static_cast<int>(result);
        {
            std::unique_lock lock(state_mutex);
            if (!state_changed.wait_for(lock, std::chrono::seconds(15), [] { return started || finished; }) || !started) {
                lock.unlock(); next->EndRecording(); return -4;
            }
        }
        recorder = std::move(next);
        return 0;
    } catch (...) { return -3; }
}

extern "C" int serashot_record_stop(wchar_t* error, int error_capacity) {
    if (!recorder) return -1;
    recorder->EndRecording();
    std::unique_lock lock(state_mutex);
    if (!state_changed.wait_for(lock, std::chrono::seconds(30), [] { return finished; })) {
        if (error && error_capacity > 0) {
            int stage = serashot_finalize_stage.load();
            const wchar_t* detail = L"stopping capture";
            switch (stage) {
                case 1: detail = L"calling the media writer to finalize"; break;
                case 2: detail = L"waiting for the media writer to finalize"; break;
                case 3: detail = L"shutting down the media sink"; break;
                case 4: detail = L"waiting for the MP4 file"; break;
                case 5: case 6: detail = L"stopping screen capture"; break;
                case 7: detail = L"stopping audio capture"; break;
                case 8: detail = L"completing recorder cleanup"; break;
            }
            _snwprintf_s(error, error_capacity, _TRUNCATE, L"Timed out %s. Try stopping again; the file may be incomplete.", detail);
        }
        return -2;
    }
    bool ok = succeeded;
    if (!ok && error && error_capacity > 0) wcsncpy_s(error, error_capacity, failure.c_str(), _TRUNCATE);
    lock.unlock();
    // The callback has fired, but its task continuation may still be running.
    recorder->WaitForCompletion();
    recorder.reset();
    return ok ? 0 : -3;
}
