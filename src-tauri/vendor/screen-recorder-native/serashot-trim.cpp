#include <winrt/Windows.Foundation.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Storage.h>
#include <winrt/Windows.Media.Editing.h>
#include <winrt/Windows.Media.Transcoding.h>
#include <winrt/Windows.Media.MediaProperties.h>
#include <algorithm>
#include <string>
#include <cwchar>
#pragma comment(lib, "windowsapp.lib")

// Called on a worker thread. Times use 100 ns units, as does Windows Media.
extern "C" int serashot_trim_video(const wchar_t* input, const wchar_t* output, long long start, long long end, wchar_t* error, int error_capacity) {
    try {
        winrt::init_apartment(winrt::apartment_type::multi_threaded);
        struct ApartmentGuard { ~ApartmentGuard() { winrt::uninit_apartment(); } } apartment;
        using namespace winrt::Windows::Storage;
        using namespace winrt::Windows::Media::Editing;
        using namespace winrt::Windows::Media::Transcoding;
        auto source = StorageFile::GetFileFromPathAsync(input).get();
        auto destination = StorageFile::GetFileFromPathAsync(output).get();
        auto clip = MediaClip::CreateFromFileAsync(source).get();
        auto duration = clip.OriginalDuration().count();
        if (start < 0 || end < 0 || start >= duration || end >= duration - start) throw winrt::hresult_invalid_argument(L"Invalid trim range");
        clip.TrimTimeFromStart(winrt::Windows::Foundation::TimeSpan(start));
        clip.TrimTimeFromEnd(winrt::Windows::Foundation::TimeSpan(end));
        MediaComposition composition;
        composition.Clips().Append(clip);
        auto result = composition.RenderToFileAsync(destination, MediaTrimmingPreference::Precise).get();
        if (result != TranscodeFailureReason::None) throw winrt::hresult_error(winrt::hresult{static_cast<int32_t>(0x80004005)}, L"Windows could not render the trimmed video");
        return 0;
    } catch (winrt::hresult_error const& e) {
        if (error && error_capacity > 0) { wcsncpy_s(error, error_capacity, e.message().c_str(), _TRUNCATE); }
        return static_cast<int>(e.code().value);
    } catch (...) {
        if (error && error_capacity > 0) { wcsncpy_s(error, error_capacity, L"Unexpected video trimming error", _TRUNCATE); }
        return -1;
    }
}

extern "C" int serashot_video_frame_rate(const wchar_t* input, unsigned int* numerator, unsigned int* denominator) {
    try {
        winrt::init_apartment(winrt::apartment_type::multi_threaded);
        struct ApartmentGuard { ~ApartmentGuard() { winrt::uninit_apartment(); } } apartment;
        auto source = winrt::Windows::Storage::StorageFile::GetFileFromPathAsync(input).get();
        auto clip = winrt::Windows::Media::Editing::MediaClip::CreateFromFileAsync(source).get();
        auto rate = clip.GetVideoEncodingProperties().FrameRate();
        *numerator = rate.Numerator(); *denominator = rate.Denominator();
        return (*numerator && *denominator) ? 0 : -1;
    } catch (winrt::hresult_error const& e) { return static_cast<int>(e.code().value); } catch (...) { return -1; }
}
