#pragma once

#include <array>
#include <cerrno>
#include <cstdio>
#include <cstdlib>
#include <fstream>
#include <iomanip>
#include <optional>
#include <sstream>
#include <string>
#include <sys/stat.h>
#include <unistd.h>

template <std::size_t ChannelCount>
class HardwarePortSettings {
public:
    using Selections = std::array<std::optional<std::string>, ChannelCount>;

    Selections capture{};
    Selections playback{};

    bool load(const char* home, const char* profile)
    {
        if (const auto* inline_profile = std::getenv("KLANGKERN_PORT_PROFILE")) {
            std::istringstream file(inline_profile);
            return read(file);
        }
        if (!home || !*home)
            return true;
        directory_ = std::string(home) + "/.klangkern";
        path_ = directory_ + "/hardware-ports";
        if (profile && *profile) {
            const std::string name(profile);
            if (name.find_first_not_of("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_-") != std::string::npos)
                return false;
            path_ += "." + name;
        }
        path_ += ".conf";

        errno = 0;
        std::ifstream file(path_);
        if (!file)
            return errno == ENOENT;
        return read(file);
    }

    bool read(std::istream& file)
    {

        Selections saved_capture{}, saved_playback{};
        std::string line;
        while (std::getline(file, line)) {
            std::istringstream row(line);
            std::string direction, port, extra;
            unsigned id;
            if (!(row >> direction >> id) || id == 0 || id > ChannelCount
                || (direction != "capture" && direction != "playback"))
                return false;
            row >> std::ws;
            if (row.peek() != '"' || !(row >> std::quoted(port)) || (row >> extra))
                return false;
            auto& selection = (direction == "capture" ? saved_capture : saved_playback)[id - 1];
            if (selection)
                return false;
            selection = port;
        }
        if (!file.eof())
            return false;

        capture = std::move(saved_capture);
        playback = std::move(saved_playback);
        return true;
    }

    bool save() const
    {
        if (path_.empty() || (mkdir(directory_.c_str(), S_IRWXU) != 0 && errno != EEXIST))
            return false;

        std::ostringstream data;
        for (std::size_t index = 0; index < ChannelCount; ++index) {
            if (capture[index])
                data << "capture " << index + 1 << ' ' << std::quoted(*capture[index]) << '\n';
            if (playback[index])
                data << "playback " << index + 1 << ' ' << std::quoted(*playback[index]) << '\n';
        }

        auto temporary = path_ + ".XXXXXX";
        const int file = mkstemp(temporary.data());
        if (file < 0)
            return false;

        const auto contents = data.str();
        std::size_t offset = 0;
        while (offset < contents.size()) {
            const auto written = write(file, contents.data() + offset, contents.size() - offset);
            if (written < 0 && errno == EINTR)
                continue;
            if (written <= 0)
                break;
            offset += static_cast<std::size_t>(written);
        }

        const bool flushed = offset == contents.size() && fsync(file) == 0;
        const bool closed = close(file) == 0;
        if (flushed && closed && std::rename(temporary.c_str(), path_.c_str()) == 0)
            return true;

        unlink(temporary.c_str());
        return false;
    }

private:
    std::string directory_;
    std::string path_;
};
