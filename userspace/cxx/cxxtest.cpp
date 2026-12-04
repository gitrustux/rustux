// Copyright 2026 The Rustux Authors
//
// Use of this source code is governed by a MIT-style
// license that can be found in the LICENSE file or at
// https://opensource.org/licenses/MIT

// cxxtest: C++ on Rustux (2026-12-03, W3: libc++, libc++abi and libunwind
// from LLVM 18, the libcxx port). Exceptions (through several frames, of
// standard and own types, rethrown, across threads), RTTI, the containers
// and strings, iostreams and string streams, threads, mutexes, condition
// variables, shared mutexes, atomics and their waits, thread_local,
// futures, std::filesystem, chrono, regex, std::format, number
// conversions both ways, wide strings, random_device, and a global
// object's destructor at exit.

#include <algorithm>
#include <atomic>
#include <chrono>
#include <condition_variable>
#include <cstdio>
#include <exception>
#include <filesystem>
#include <format>
#include <fstream>
#include <future>
#include <iostream>
#include <map>
#include <memory>
#include <mutex>
#include <numeric>
#include <random>
#include <regex>
#include <shared_mutex>
#include <sstream>
#include <stdexcept>
#include <string>
#include <thread>
#include <typeinfo>
#include <unordered_map>
#include <vector>

static int failed;

static void check(bool ok, const char *what) {
    std::cout << "  " << (ok ? "ok  " : "FAIL") << " " << what << "\n";
    if (!ok) failed++;
}

// A global object: built before main, destroyed after it (at exit)
struct Global {
    std::string name = "global";
    Global() {}
    ~Global() { std::fputs("cxxtest: the global object's destructor ran\n", stdout); }
};
static Global global;

struct MyError : std::runtime_error {
    int code;
    explicit MyError(int c) : std::runtime_error("mine"), code(c) {}
};

static int depth3(int x) {
    if (x > 2) throw MyError(x);
    return x;
}
static int depth2(int x) {
    std::vector<int> v(10, x); // unwound on the way out
    return depth3(x) + v[0];
}
static int depth1(int x) { return depth2(x + 1); }

struct Base { virtual ~Base() = default; virtual int f() const { return 1; } };
struct Derived : Base { int f() const override { return 2; } };

static thread_local int tl_value = 5;

int main() {
    std::cout << "cxxtest: C++ (libc++ " << _LIBCPP_VERSION << ")\n";

    // 1. Exceptions
    {
        int caught = 0;
        try {
            depth1(5);
        } catch (const MyError &e) {
            caught = e.code;
        }
        check(caught == 6, "an exception of the program's own type, thrown three frames down and caught");
        bool std_caught = false;
        try {
            std::vector<int> v;
            (void)v.at(3);
        } catch (const std::out_of_range &) {
            std_caught = true;
        }
        check(std_caught, "std::out_of_range from vector::at");
        int rethrown = 0;
        try {
            try {
                throw 42;
            } catch (...) {
                throw;
            }
        } catch (int v) {
            rethrown = v;
        }
        check(rethrown == 42, "catch (...) and rethrow");
        std::exception_ptr ep;
        std::thread t([&] {
            try {
                throw std::logic_error("from a thread");
            } catch (...) {
                ep = std::current_exception();
            }
        });
        t.join();
        std::string what;
        try {
            std::rethrow_exception(ep);
        } catch (const std::logic_error &e) {
            what = e.what();
        }
        check(what == "from a thread", "an exception carried from one thread to another (exception_ptr)");
    }

    // 2. RTTI
    {
        std::unique_ptr<Base> b = std::make_unique<Derived>();
        check(dynamic_cast<Derived *>(b.get()) != nullptr && b->f() == 2, "virtual calls and dynamic_cast");
        const Base &ref = *b;
        check(typeid(ref) == typeid(Derived), "typeid");
    }

    // 3. Containers, strings, algorithms
    {
        std::map<std::string, int> m{{"b", 2}, {"a", 1}, {"c", 3}};
        std::unordered_map<int, std::string> u;
        for (int i = 0; i < 1000; i++) u[i] = std::to_string(i * i);
        std::vector<int> v(100);
        std::iota(v.begin(), v.end(), 1);
        std::sort(v.begin(), v.end(), std::greater<int>());
        check(m.begin()->first == "a" && u[30] == "900" && v.front() == 100 &&
                  std::accumulate(v.begin(), v.end(), 0) == 5050,
              "map, unordered_map, vector, sort, accumulate");
        std::string s = "Rustica";
        s += " OS";
        check(s.substr(0, 7) == "Rustica" && s.find("OS") == 8 && s.size() == 10, "std::string");
    }

    // 4. Streams and conversions
    {
        std::ostringstream o;
        o << 3.25 << " " << 42 << " " << std::hex << 255;
        std::istringstream in("17 2.5 word");
        int i;
        double d;
        std::string w;
        in >> i >> d >> w;
        check(o.str() == "3.25 42 ff" && i == 17 && d == 2.5 && w == "word", "string streams both ways");
        check(std::stoi("-123") == -123 && std::stod("6.5e2") == 650.0 && std::to_string(1.5).rfind("1.5", 0) == 0,
              "stoi, stod, to_string");
        std::wstring ws = std::to_wstring(77);
        check(ws == L"77" && std::stol(L"99") == 99, "wide strings: to_wstring, stol");
        check(std::format("{} {:>5} {:.2f}", "fox", 42, 3.14159) == "fox    42 3.14", "std::format");
    }

    // 5. Threads, locks, atomics
    {
        std::mutex mu;
        std::condition_variable cv;
        int ready = 0;
        std::atomic<int> sum{0};
        std::vector<std::thread> ts;
        for (int k = 0; k < 8; k++) {
            ts.emplace_back([&, k] {
                for (int j = 0; j < 1000; j++) sum.fetch_add(1);
                std::lock_guard<std::mutex> g(mu);
                ready += k;
                cv.notify_one();
            });
        }
        {
            std::unique_lock<std::mutex> g(mu);
            cv.wait(g, [&] { return ready == 28; });
        }
        for (auto &t : ts) t.join();
        check(sum.load() == 8000 && ready == 28, "8 threads, a mutex, a condition variable, an atomic counter");
        std::atomic<int> flag{0};
        std::thread waker([&] {
            std::this_thread::sleep_for(std::chrono::milliseconds(50));
            flag.store(1);
            flag.notify_one();
        });
        flag.wait(0);
        waker.join();
        check(flag.load() == 1, "atomic wait and notify (C++20)");
        std::shared_mutex sm;
        int shared_val = 0;
        std::vector<std::thread> rs;
        for (int k = 0; k < 4; k++)
            rs.emplace_back([&] {
                for (int j = 0; j < 200; j++) {
                    if (j % 10 == 0) {
                        std::unique_lock w(sm);
                        shared_val++;
                    } else {
                        std::shared_lock r(sm);
                        (void)shared_val;
                    }
                }
            });
        for (auto &t : rs) t.join();
        check(shared_val == 80, "shared_mutex: readers and writers");
        int seen = 0;
        std::thread tlt([&] {
            tl_value = 9;
            seen = tl_value;
        });
        tlt.join();
        check(seen == 9 && tl_value == 5, "thread_local: each thread its own");
        auto f = std::async(std::launch::async, [] { return 6 * 7; });
        check(f.get() == 42, "std::async and a future");
    }

    // 6. std::filesystem
    {
        namespace fs = std::filesystem;
        fs::path dir = "/tmp/cxxtest-dir";
        std::error_code ec;
        fs::remove_all(dir, ec);
        fs::create_directories(dir / "a" / "b");
        { std::ofstream(dir / "a" / "one.txt") << "hello"; }
        { std::ofstream(dir / "a" / "b" / "two.txt") << "hello world"; }
        int files = 0;
        uintmax_t bytes = 0;
        for (auto &e : fs::recursive_directory_iterator(dir))
            if (e.is_regular_file()) {
                files++;
                bytes += e.file_size();
            }
        std::ifstream in(dir / "a" / "one.txt");
        std::string content;
        in >> content;
        fs::rename(dir / "a" / "one.txt", dir / "uno.txt");
        bool moved = fs::exists(dir / "uno.txt") && !fs::exists(dir / "a" / "one.txt");
        auto sp = fs::space("/tmp");
        auto removed = fs::remove_all(dir);
        check(files == 2 && bytes == 16 && content == "hello", "create_directories, files, a recursive listing, file_size");
        check(moved && removed == 5 && !fs::exists(dir), "rename and remove_all");
        check(sp.capacity > 0 && fs::current_path().is_absolute(), "space and current_path");
    }

    // 7. chrono, regex, random
    {
        auto t0 = std::chrono::steady_clock::now();
        std::this_thread::sleep_for(std::chrono::milliseconds(30));
        auto ms = std::chrono::duration_cast<std::chrono::milliseconds>(std::chrono::steady_clock::now() - t0).count();
        check(ms >= 30 && ms < 2000, "steady_clock and sleep_for");
        std::regex re(R"((\w+)@(\w+)\.com)");
        std::smatch m;
        std::string text = "write to fox@rustux.com today";
        check(std::regex_search(text, m, re) && m[1] == "fox" && m[2] == "rustux" &&
                  std::regex_replace(std::string("a1b22c333"), std::regex("[0-9]+"), "#") == "a#b#c#",
              "regex_search and regex_replace");
        std::random_device rd;
        std::mt19937 gen(rd());
        std::uniform_int_distribution<int> dist(1, 6);
        int x = dist(gen);
        check(x >= 1 && x <= 6, "random_device and a distribution");
    }

    check(global.name == "global", "a global object built before main");
    std::cout << "cxxtest: " << (failed ? "FAILED" : "all passed") << std::endl;
    return failed != 0;
}
