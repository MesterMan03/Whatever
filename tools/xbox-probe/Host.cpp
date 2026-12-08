#include <windows.h>
#include <windows.ui.xaml.media.dxinterop.h>
#include <winrt/Windows.ApplicationModel.h>
#include <winrt/Windows.ApplicationModel.Activation.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Gaming.Input.h>
#include <winrt/Windows.Storage.h>
#include <winrt/Windows.UI.Xaml.Controls.h>
#include <chrono>
#include <string>

using namespace winrt;
using namespace Windows::UI::Xaml;
using namespace Windows::UI::Xaml::Controls;
using namespace Windows::Gaming::Input;
void NativeClear(ISwapChainPanelNative*);

// Keep startup errors readable even if XAML never reaches OnLaunched.
static void LogFile(wchar_t const* name, std::wstring_view text) noexcept {
    try {
        OutputDebugStringW((std::wstring(name) + L" | " + std::wstring(text) + L"\n").c_str());
        auto path = Windows::Storage::ApplicationData::Current().LocalFolder().Path() + L"\\" + name;
        file_handle file{CreateFile2(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ, CREATE_ALWAYS, nullptr)};
        if (file) {
            auto bytes = to_string(text);
            DWORD written{};
            WriteFile(file.get(), bytes.data(), static_cast<DWORD>(bytes.size()), &written, nullptr);
        }
    } catch (...) { OutputDebugStringW(L"Could not write probe diagnostic\n"); }
}

struct App : ApplicationT<App> {
    SwapChainPanel panel{nullptr}, nativePanel{nullptr};
    TextBlock status{nullptr}, input{nullptr}, nativeStatus{nullptr}, vmStatus{nullptr};
    DispatcherTimer timer{nullptr};
    HMODULE library{};
    void* gpu{};
    using Open = void* (*)(void*, char*, size_t);
    using Frame = int (*)(void*, unsigned, char*, size_t);
    using Close = void (*)(void*);
    Frame frame{};
    Close close{};
    std::wstring adapter;
    int lastButtons = -1;
    bool presented = false;

    fire_and_forget TestMod() {
        auto lifetime = get_strong();
        apartment_context ui;
        std::wstring result;
        vmStatus.Text(L"Starting TypeScript mod with Pulley...");
        LogFile(L"mod.txt", L"Starting Pulley VM");
        co_await resume_background();
        try {
            auto dll = LoadPackagedLibrary(L"whatever_script_vm.dll", 0);
            if (!dll) throw_last_error();
            // Wasmtime caches its engine for the process lifetime. Keep its module loaded.
            using Run = int (*)(const char*, const char*, char*, size_t);
            auto run = reinterpret_cast<Run>(GetProcAddress(dll, "probe_mod"));
            if (!run) throw_last_error();
            auto location = Windows::ApplicationModel::Package::Current().InstalledLocation().Path();
            auto path = to_string(location);
            auto cache = to_string(Windows::Storage::ApplicationData::Current().LocalCacheFolder().Path());
            char msg[2048]{};
            const int rc = run(path.c_str(), cache.c_str(), msg, sizeof(msg));
            result = rc ? L"VM failed: " : L"";
            result += to_hstring(msg).c_str();
        } catch (hresult_error const& e) { result = L"VM initialization failed: " + std::wstring(e.message()); }
        LogFile(L"mod.txt", result);
        co_await ui;
        vmStatus.Text(result);
    }

    void Message(std::wstring text) {
        status.Text(text);
        // Persist the most recent stage even if a driver terminates the process.
        LogFile(L"probe.txt", text);
    }

    void StartGPU() {
        Message(L"Loading packaged graphics DLL");
        library = LoadPackagedLibrary(L"probe_gpu.dll", 0);
        if (!library) { Message(L"Load probe_gpu.dll failed, Windows error " + std::to_wstring(GetLastError())); return; }
        auto open = reinterpret_cast<Open>(GetProcAddress(library, "probe_open"));
        frame = reinterpret_cast<Frame>(GetProcAddress(library, "probe_frame"));
        close = reinterpret_cast<Close>(GetProcAddress(library, "probe_close"));
        if (!open || !frame || !close) { Message(L"Missing graphics DLL entry point"); return; }
        Message(L"Opening DX12 adapter and compiling triangle shader");
        auto native = panel.as<ISwapChainPanelNative>();
        char details[1024]{};
        gpu = open(native.get(), details, sizeof(details));
        if (!gpu) { Message(to_hstring(details).c_str()); return; }
        adapter = to_hstring(details).c_str();
        Message(adapter + L" / waiting for first frame");
    }

    void Tick() {
        auto pads = Gamepad::Gamepads();
        bool connected = pads.Size() != 0;
        bool pressed = connected && (pads.GetAt(0).GetCurrentReading().Buttons & GamepadButtons::A) != GamepadButtons::None;
        int state = !connected ? 0 : pressed ? 2 : 1;
        if (state != lastButtons) {
            input.Text(!connected ? L"Connect a controller" : pressed ? L"A held" : L"Controller connected. Hold A to turn the triangle orange.");
            lastButtons = state;
        }
        if (!gpu) return;
        char details[1024]{};
        int result = frame(gpu, pressed, details, sizeof(details));
        if (result < 0) { Message(to_hstring(details).c_str()); close(gpu); gpu = nullptr; }
        if (result > 0 && !presented) { presented = true; Message(adapter + L" / triangle presented"); }
    }

    App() { RequestedTheme(ApplicationTheme::Dark); }

    void OnLaunched(Windows::ApplicationModel::Activation::LaunchActivatedEventArgs const&) {
        try { Launch(); }
        catch (hresult_error const& e) { LogFile(L"probe.txt", e.message()); throw; }
    }

    void Launch() {
        if (panel) { Window::Current().Activate(); return; }
        StackPanel layout;
        layout.HorizontalAlignment(HorizontalAlignment::Center);
        layout.VerticalAlignment(VerticalAlignment::Center);
        TextBlock title;
        title.Text(L"Whatever  /  Xbox graphics probe");
        title.FontSize(32);
        layout.Children().Append(title);
        nativeStatus = TextBlock();
        layout.Children().Append(nativeStatus);
        nativePanel = SwapChainPanel();
        nativePanel.Width(640);
        nativePanel.Height(12);
        layout.Children().Append(nativePanel);
        panel = SwapChainPanel();
        panel.Width(640);
        panel.Height(360);
        layout.Children().Append(panel);
        status = TextBlock();
        status.TextWrapping(TextWrapping::Wrap);
        status.MaxWidth(640);
        layout.Children().Append(status);
        input = TextBlock();
        layout.Children().Append(input);
        vmStatus = TextBlock();
        vmStatus.MaxWidth(640);
        vmStatus.TextWrapping(TextWrapping::Wrap);
        layout.Children().Append(vmStatus);
        Window::Current().Content(layout);
        Window::Current().Activate();
        timer = DispatcherTimer();
        timer.Interval(std::chrono::milliseconds(33));
        bool started = false;
        timer.Tick([this, started](auto&&, auto&&) mutable {
            try {
                if (!started) {
                    started = true;
                    try {
                        NativeClear(nativePanel.as<ISwapChainPanelNative>().get());
                        nativeStatus.Text(L"Native D3D12 clear presented");
                    } catch (hresult_error const& e) { nativeStatus.Text(L"Native D3D12: " + e.message()); }
                    LogFile(L"native.txt", nativeStatus.Text());
                    TestMod();
                    StartGPU();
                }
                Tick();
            } catch (hresult_error const& e) { timer.Stop(); Message(e.message().c_str()); }
        });
        timer.Start();
    }

    ~App() {
        if (gpu && close) close(gpu);
        if (library) FreeLibrary(library);
    }
};

int WINAPI wWinMain(HINSTANCE, HINSTANCE, PWSTR, int) {
    try {
        init_apartment(apartment_type::multi_threaded);
        LogFile(L"activation.txt", L"Starting XAML");
        Application::Start([](auto&&) {
            try { make<App>(); }
            catch (hresult_error const& e) { LogFile(L"activation.txt", e.message()); throw; }
        });
        return 0;
    } catch (hresult_error const& e) {
        LogFile(L"startup-error.txt", e.message());
        return e.code();
    }
}
