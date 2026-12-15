#include <windows.h>
#include <expandedresources.h>
#include <gamingdeviceinformation.h>
#include <winrt/Windows.System.h>
#include <winrt/Windows.UI.h>
#include <winrt/Windows.UI.Core.h>
#include <winrt/Windows.Graphics.Display.Core.h>
#include <winrt/Windows.UI.ViewManagement.h>
#include <winrt/Windows.UI.Xaml.Media.h>
#include <windows.ui.xaml.media.dxinterop.h>
#include <winrt/Windows.ApplicationModel.h>
#include <winrt/Windows.ApplicationModel.Activation.h>
#include <winrt/Windows.Foundation.Collections.h>
#include <winrt/Windows.Gaming.Input.h>
#include <winrt/Windows.Storage.h>
#include <winrt/Windows.UI.Xaml.Controls.h>
#include <winrt/Windows.UI.Xaml.Controls.Primitives.h>
#include <winrt/Windows.UI.Xaml.Input.h>
#include <chrono>
#include <string>

using namespace winrt;
using namespace Windows::UI::Xaml;
using namespace Windows::UI::Xaml::Controls;
using namespace Windows::Gaming::Input;

struct Reading { uint32_t connected{}, buttons{}; float axes[6]{}; };
static void Record(hstring const& msg) {
    auto path = Windows::Storage::ApplicationData::Current().LocalFolder().Path() + L"\\player.txt";
    file_handle file{CreateFile2(path.c_str(), GENERIC_WRITE, FILE_SHARE_READ, CREATE_ALWAYS, nullptr)};
    if (file) { auto bytes = to_string(msg); DWORD count{}; WriteFile(file.get(), bytes.data(), static_cast<DWORD>(bytes.size()), &count, nullptr); }
    OutputDebugStringW(msg.c_str());
}

struct App : ApplicationT<App> {
    Grid grid{nullptr};
    SwapChainPanel panel{nullptr};
    Grid loadingScreen{nullptr};
    ProgressRing throbber{nullptr};
    TextBlock message{nullptr};
    DispatcherTimer timer{nullptr};
    bool ticking{}, failed{}, pending{};
    uint64_t frameGeneration{};
    void* player{};
    bool started{}, presented{};
    using Open = void* (*)(void*, const char*, const char*, uint32_t, uint32_t, const char*, int*, char*, size_t);
    using Frame = int (*)(void*, const Reading*, char*, size_t);
    using Suspend = void (*)(void*, int);
    using Close = void (*)(void*);
    Frame frame{}; Suspend suspend{}; Close close{};
    using Key = int (*)(void*,uint32_t,uint32_t,int,int,uint32_t);
    using Character = void (*)(void*,uint32_t);
    Key key{}; Character character{};
    using EditRequest = uint32_t (*)(void*, const char**, size_t*);
    using EditFinish = void (*)(void*, int, const char*, size_t);
    EditRequest editRequest{};
    EditFinish editFinish{};
    bool editing{}, waitForRelease{};
    uint32_t width{1280},height{720};
    hstring displayInfo;
    hstring previous;
    hstring resourceMode;
    App() {
        RequestedTheme(ApplicationTheme::Dark);
        RequiresPointerMode(ApplicationRequiresPointerMode::WhenRequested);
        Suspending([this](auto&&, auto&&) { StopFrames(); if (player) suspend(player,1); });
        Resuming([this](auto&&, auto&&) { if (player) suspend(player,0); StartFrames(); });
    }
    void LogStatus(hstring const& value) {
        hstring memory;
        try {
            using Windows::System::MemoryManager;
            memory = L" | memory MiB " + to_hstring(MemoryManager::AppMemoryUsage() >> 20)
                + L"/" + to_hstring(MemoryManager::AppMemoryUsageLimit() >> 20);
        } catch (hresult_error const&) { /* Optional on older systems. */ }
        Record(value + L" | resources: " + resourceMode + memory + L" | " + displayInfo);
    }
    void Status(hstring const& value) {
        if (previous != value) { previous=value; message.Text(value); LogStatus(value); }
    }
    StackPanel unlockPanel{nullptr};
    PasswordBox password{nullptr};
    bool awaitingPassword{};
    std::string secret;
    void ShowPassword(bool retry) {
        awaitingPassword=true;
        SetBusy(false);
        Status(retry ? L"Incorrect password or damaged packs" : L"Enter the password for this build");
        unlockPanel.Visibility(Visibility::Visible);
        password.Focus(FocusState::Programmatic);
    }
    void SubmitPassword() {
        if (!awaitingPassword || password.Password().empty()) return;
        secret=to_string(password.Password());
        password.Password(L"");
        unlockPanel.Visibility(Visibility::Collapsed);
        awaitingPassword=false; started=false;
        SetBusy(true);
        StartFrames();
    }
    // Let XAML handle composition, cursor movement and the Xbox software
    // keyboard. The game loop keeps presenting behind the system dialog.
    static fire_and_forget Edit(weak_ref<App> weak, std::string draft, uint32_t limit) {
        int status = -1;
        std::string result;
        try {
            TextBox box;
            box.AcceptsReturn(true);
            box.TextWrapping(TextWrapping::Wrap);
            box.IsTextPredictionEnabled(true);
            box.MaxLength(static_cast<int32_t>(limit));
            box.MinHeight(110);
            box.MaxHeight(230);
            box.Text(to_hstring(draft));
            box.Loaded([](auto const& sender, auto const&) {
                auto input=sender.template as<TextBox>();
                input.Focus(FocusState::Programmatic);
                input.Select(static_cast<int32_t>(input.Text().size()),0);
                try {
                    Windows::UI::ViewManagement::InputPane::GetForCurrentView().TryShow();
                } catch(hresult_error const&) { /* A still focuses the text box. */ }
            });
            ContentDialog dialog;
            dialog.Content(box);
            dialog.PrimaryButtonText(L"Done");
            dialog.CloseButtonText(L"Cancel");
            auto choice=co_await dialog.ShowAsync();
            if (choice==ContentDialogResult::Primary) {
                result=to_string(box.Text());
                status=1;
            } else status=0;
        } catch (hresult_error const&) { /* Offer the caller its own editor. */ }
        if (auto self=weak.get(); self && self->player) {
            self->editFinish(self->player,status,result.c_str(),result.size());
            self->editing=false;
            self->waitForRelease=true;
        }
    }
    bool Tick(int& delayUs) {
        char text[1024]{};
        if (!started) {
            started=true;
            Status(L"Opening renderer and packed game");
            static const auto library=LoadPackagedLibrary(L"whatever_engine.dll",0);
            if (!library) throw_last_error();
            auto open=reinterpret_cast<Open>(GetProcAddress(library,"whatever_open"));
            frame=reinterpret_cast<Frame>(GetProcAddress(library,"whatever_frame"));
            suspend=reinterpret_cast<Suspend>(GetProcAddress(library,"whatever_suspend"));
            close=reinterpret_cast<Close>(GetProcAddress(library,"whatever_close"));
            key=reinterpret_cast<Key>(GetProcAddress(library,"whatever_key"));
            character=reinterpret_cast<Character>(GetProcAddress(library,"whatever_character"));
            editRequest=reinterpret_cast<EditRequest>(GetProcAddress(library,"whatever_edit_request"));
            editFinish=reinterpret_cast<EditFinish>(GetProcAddress(library,"whatever_edit_finish"));
            if (!key || !character || !open || !frame || !suspend || !close || !editRequest || !editFinish) throw hresult_error(E_FAIL,L"Missing UWP player entry point");
            auto root=to_string(Windows::ApplicationModel::Package::Current().InstalledLocation().Path()+L"\\Game");
            auto local=to_string(Windows::Storage::ApplicationData::Current().LocalFolder().Path());
            int unlock{};
            player=open(panel.as<ISwapChainPanelNative>().get(),root.c_str(),local.c_str(),width,height,secret.empty()?nullptr:secret.c_str(),&unlock,text,sizeof(text));
            if (!secret.empty()) {SecureZeroMemory(secret.data(),secret.size()); secret.clear();}
            if (unlock) { StopFrames(); ShowPassword(unlock==2); return false; }
            if (!player) throw hresult_error(E_FAIL,to_hstring(text));
        }
        Reading input;
        auto pads=Gamepad::Gamepads();
        if (pads.Size()) {
            auto g=pads.GetAt(0).GetCurrentReading();
            input={1,static_cast<uint32_t>(g.Buttons),{float(g.LeftThumbstickX),float(g.LeftThumbstickY),float(g.RightThumbstickX),float(g.RightThumbstickY),float(g.LeftTrigger),float(g.RightTrigger)}};
        }
        if (editing || waitForRelease) {
            if (!editing && !input.buttons) waitForRelease=false;
            input=Reading{input.connected};
        }
        auto result=frame(player,&input,text,sizeof(text));
        if (result==2) { StopFrames(); Exit(); return false; }
        if (result<0) throw hresult_error(E_FAIL,to_hstring(text));
        if (!editing && presented) {
            const char* data{};
            size_t length{};
            if (auto limit=editRequest(player,&data,&length)) {
                editing=true;
                Edit(get_weak(),length ? std::string(data,length) : std::string{},limit);
            }
        }
        // whatever_frame returns 3 for a generic retry, or 3 + the time
        // remaining until the Rust frame clock's next deadline.
        if (result>3) { delayUs=result-3; return false; }
        if (result==1) {
            if (text[0]) LogStatus(to_hstring(text));
            if (!presented) {
                presented=true;
                SetBusy(false);
                uint32_t index{};
                if (grid.Children().IndexOf(loadingScreen,index)) grid.Children().RemoveAt(index);
                grid.UpdateLayout();
                // Return to XAML once to commit the overlay removal before continuous draws.
                return false;
            }
        } else if (!presented && text[0]) Status(to_hstring(text));
        return result==1;
    }
    void SelectDisplay() {
        GAMING_DEVICE_MODEL_INFORMATION info{};
        bool seriesX=SUCCEEDED(GetGamingDeviceModelInformation(&info)) &&
            (info.deviceId==GAMING_DEVICE_DEVICE_ID_XBOX_SERIES_X || info.deviceId==GAMING_DEVICE_DEVICE_ID_XBOX_SERIES_X_DEVKIT);
        if (seriesX) {width=3840; height=2160;}
        displayInfo=seriesX ? L"Xbox Series X" : L"UWP";
        try {
            auto hdmi=Windows::Graphics::Display::Core::HdmiDisplayInformation::GetForCurrentView();
            if (hdmi) {
                auto mode=hdmi.GetCurrentDisplayMode();
                if (mode) displayInfo=displayInfo+L" HDMI "+to_hstring(mode.ResolutionWidthInRawPixels())+L"x"+to_hstring(mode.ResolutionHeightInRawPixels())+L" @ "+to_hstring(mode.RefreshRate())+L" Hz";
            }
        } catch (hresult_error const&) {displayInfo=displayInfo+L" HDMI mode unavailable";}
    }
    void ConnectKeyboard() {
        using namespace Windows::UI::Core;
        using Windows::System::VirtualKey;
        // The pad is polled by the engine. A second Back action from XAML
        // would suspend the title when the game handles B in its own UI.
        SystemNavigationManager::GetForCurrentView().BackRequested(
            [this](auto&&, BackRequestedEventArgs const& e) { if (!editing) e.Handled(true); });
        auto window=Window::Current().CoreWindow();
        window.Dispatcher().AcceleratorKeyActivated([this,window](auto&&, AcceleratorKeyEventArgs const& e) {
            if (!player || editing) return;
            auto type=e.EventType();
            bool down=type==CoreAcceleratorKeyEventType::KeyDown || type==CoreAcceleratorKeyEventType::SystemKeyDown;
            if (!down && type!=CoreAcceleratorKeyEventType::KeyUp && type!=CoreAcceleratorKeyEventType::SystemKeyUp) return;
            auto vk=static_cast<uint32_t>(e.VirtualKey());
            if (e.VirtualKey()==VirtualKey::GamepadB) { e.Handled(true); return; }
            if (vk>=195 && vk<=218) return; // XAML's synthetic gamepad navigation keys
            auto state=e.KeyStatus();
            auto held=[&](VirtualKey k){return (window.GetKeyState(k)&CoreVirtualKeyStates::Down)!=CoreVirtualKeyStates::None;};
            uint32_t mods=(held(VirtualKey::Control)?1u:0u) | (held(VirtualKey::Shift)?2u:0u) | (held(VirtualKey::Menu)?4u:0u);
            uint32_t scan=state.ScanCode | (state.IsExtendedKey ? 0xE000u : 0u);
            if (key(player,scan,vk,down,state.WasKeyDown && down,mods)) e.Handled(true);
        });
        window.CharacterReceived([this](auto&&, CharacterReceivedEventArgs const& e) {
            if (player && !editing) character(player,e.KeyCode());
        });
        window.Activated([this](auto&&, WindowActivatedEventArgs const& e) {
            if (player && e.WindowActivationState()==CoreWindowActivationState::Deactivated)
                key(player,0,0,0,0,0);
        });
    }
    void SetBusy(bool busy) {
        throbber.IsActive(busy);
        throbber.Visibility(busy ? Visibility::Visible : Visibility::Collapsed);
    }
    void CreateLoadingScreen() {
        using Windows::UI::Colors;
        using Windows::UI::Xaml::Media::SolidColorBrush;
        loadingScreen=Grid();
        loadingScreen.Background(SolidColorBrush(Colors::Black()));
        StackPanel content;
        content.HorizontalAlignment(HorizontalAlignment::Left);
        content.VerticalAlignment(VerticalAlignment::Bottom);
        content.Margin(Thickness{32,32,32,32});
        content.MaxWidth(720);

        Grid row;
        ColumnDefinition indicator;
        indicator.Width(GridLength{1,GridUnitType::Auto});
        row.ColumnDefinitions().Append(indicator);
        row.ColumnDefinitions().Append(ColumnDefinition{});
        throbber=ProgressRing();
        throbber.Width(24); throbber.Height(24);
        throbber.MinWidth(0); throbber.MinHeight(0);
        throbber.Margin(Thickness{0,0,12,0});
        throbber.Foreground(SolidColorBrush(Colors::White()));
        SetBusy(true);
        row.Children().Append(throbber);
        message=TextBlock();
        message.FontSize(18);
        message.TextWrapping(TextWrapping::Wrap);
        message.VerticalAlignment(VerticalAlignment::Center);
        message.Foreground(SolidColorBrush(Colors::White()));
        Grid::SetColumn(message,1);
        row.Children().Append(message);
        content.Children().Append(row);

        unlockPanel=StackPanel();
        unlockPanel.HorizontalAlignment(HorizontalAlignment::Left);
        unlockPanel.Margin(Thickness{0,12,0,0});
        password=PasswordBox(); password.PlaceholderText(L"Build password"); password.MaxLength(256);
        Button submit; submit.Content(box_value(L"Unlock")); submit.Click([this](auto&&,auto&&){SubmitPassword();});
        password.KeyDown([this](auto&&,auto const& e){if (e.Key()==Windows::System::VirtualKey::Enter){e.Handled(true);SubmitPassword();}});
        unlockPanel.Children().Append(password); unlockPanel.Children().Append(submit); unlockPanel.Visibility(Visibility::Collapsed);
        content.Children().Append(unlockPanel);
        loadingScreen.Children().Append(content);
        grid.Children().Append(loadingScreen);
    }
    void OnLaunched(Windows::ApplicationModel::Activation::LaunchActivatedEventArgs const&) {
        if (panel) { Window::Current().Activate(); return; }
        using namespace Windows::UI::ViewManagement;
        ApplicationView::GetForCurrentView().SetDesiredBoundsMode(ApplicationViewBoundsMode::UseCoreWindow);
        SelectDisplay();
        ConnectKeyboard();
        grid=Grid();
        // Match logical panel units to buffer pixels, then fit the entire image to
        // the available TV bounds. Keep the game camera and HUD at the same aspect.
        Viewbox viewport;
        viewport.Stretch(Windows::UI::Xaml::Media::Stretch::Uniform);
        panel=SwapChainPanel(); panel.Width(width); panel.Height(height);
        viewport.Child(panel); grid.Children().Append(viewport);
        CreateLoadingScreen();
        Window::Current().Content(grid); Window::Current().Activate();
        BOOL expanded{};
        auto state=HasExpandedResources(&expanded);
        resourceMode=FAILED(state) ? L"unavailable" : expanded ? L"game" : L"shared";
        Status(L"Starting Whatever");
        StartFrames();
    }
    void StopFrames() {
        if (!ticking) return;
        timer.Stop();
        ++frameGeneration;
        ticking=false;
    }
    // Keep the handle alive until signalled, without keeping the app alive.
    // An outstanding wake from before suspension must not start a second loop.
    static fire_and_forget WaitForFrame(weak_ref<App> weak, uint64_t generation,
            Windows::UI::Core::CoreDispatcher dispatcher, winrt::handle wake) {
        co_await resume_on_signal(wake.get());
        try {
            co_await resume_foreground(dispatcher,Windows::UI::Core::CoreDispatcherPriority::Low);
        } catch (hresult_error const&) {
            co_return; // Dispatcher closed during shutdown.
        }
        if (auto self=weak.get(); self && self->frameGeneration==generation) self->DrawNext();
    }
    void ScheduleRetry(int delayUs) {
        if (delayUs>0) {
            winrt::handle wake{CreateWaitableTimerExW(nullptr,nullptr,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,TIMER_MODIFY_STATE | SYNCHRONIZE)};
            LARGE_INTEGER due{};
            due.QuadPart=-10LL*delayUs; // Relative time in 100 ns units.
            if (wake && SetWaitableTimer(wake.get(),&due,0,nullptr,nullptr,FALSE)) {
                WaitForFrame(get_weak(),frameGeneration,Window::Current().Dispatcher(),std::move(wake));
                return;
            }
        }
        timer.Start(); // Loading, missing surface or high-resolution timer unavailable.
    }
    void QueueFrame() {
        if (!ticking || pending) return;
        pending=true;
        // A XAML DispatcherTimer can quantize even a 1 ms interval to 30 FPS.
        // Leave one callback outstanding and yield to input before each present.
        Window::Current().Dispatcher().RunAsync(Windows::UI::Core::CoreDispatcherPriority::Low,
            [weak=get_weak()](){
                if (auto self=weak.get()) self->DrawNext();
            });
    }
    void DrawNext() {
        pending=false;
        if (!ticking) return;
        try {
            int delayUs{};
            if (Tick(delayUs)) QueueFrame();
            else if (ticking) ScheduleRetry(delayUs);
        } catch(hresult_error const& e) {
            failed=true; StopFrames();
            SetBusy(false);
            if (!loadingScreen.Parent()) grid.Children().Append(loadingScreen);
            Status(L"Player error: "+e.message());
        }
    }
    void StartFrames() {
        if (ticking || failed || awaitingPassword || !panel) return;
        if (!timer) {
            timer=DispatcherTimer();
            timer.Interval(std::chrono::milliseconds(4));
            timer.Tick([this](auto&&,auto&&) {timer.Stop(); QueueFrame();});
        }
        ticking=true;
        QueueFrame();
    }
    ~App(){ StopFrames(); if(player && close) close(player); }
};

int WINAPI wWinMain(HINSTANCE,HINSTANCE,PWSTR,int) {
    try { init_apartment(apartment_type::multi_threaded); Application::Start([](auto&&){make<App>();}); return 0; }
    catch(hresult_error const& e){ Record(e.message());return e.code(); }
}
