// Reads damaged copies of the samples: fuzz <samples> <work directory> <seconds> [seed]
// A crash ends the program; the file that caused it stays in the work directory.
#include <sys/resource.h>
#include <unistd.h>

#include <algorithm>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <fstream>
#include <iterator>
#include <random>
#include <string>
#include <vector>

#include "data_core.h"

namespace fs = std::filesystem;
using Clock = std::chrono::steady_clock;
static double since(Clock::time_point start) { return std::chrono::duration<double>(Clock::now() - start).count(); }

int main(int argc, char **argv) {
    if (argc < 4) return 64;
    fs::path work = argv[2];
    double seconds = atof(argv[3]);
    unsigned seed = argc > 4 ? (unsigned)atoi(argv[4]) : 1;
    fs::create_directories(work);
    struct Sample { std::string name, data; };
    std::vector<Sample> samples;
    for (auto &entry : fs::directory_iterator(argv[1])) {
        std::string e = entry.path().extension();
        if (!entry.is_regular_file() || entry.file_size() < 16 || entry.file_size() > 3000000) continue;
        if (e != ".sqlite" && e != ".db" && e != ".db3" && e != ".sqlite3" && e != ".parquet" && e != ".pq" && e != ".h5" && e != ".hdf5") continue;
        std::ifstream in(entry.path(), std::ios::binary);
        samples.push_back({entry.path().filename(), {std::istreambuf_iterator<char>(in), {}}});
    }
    if (samples.empty()) return printf("no samples\n"), 1;
    std::sort(samples.begin(), samples.end(), [](auto &a, auto &b) { return a.name < b.name; });
    std::mt19937 random(seed);
    auto below = [&](size_t n) { return (size_t)(random() % std::max<size_t>(n, 1)); };
    auto start = Clock::now();
    int files = 0, opened = 0, slow = 0;
    double longest = 0;
    char error[1024];
    while (since(start) < seconds) {
        const Sample &sample = samples[(size_t)files % samples.size()];
        std::string data = sample.data;
        size_t n = data.size();
        // Damage near the start or the end reaches the structure of the file more often.
        auto place = [&] {
            size_t near = std::min<size_t>(n, 4096);
            switch (below(4)) {
                case 0: return below(near);
                case 1: return n - 1 - below(near);
                default: return below(n);
            }
        };
        for (size_t changes = 1 + below(files % 3 ? 4 : 60); changes > 0; --changes) {
            size_t at = place();
            switch (below(5)) {
                case 0: data[at] = (char)random(); break;
                case 1: data[at] ^= (char)(1 << below(8)); break;
                case 2: data[at] = (char)(below(2) ? 0xff : 0x7f); break;
                case 3:  // a large or small number
                    for (size_t i = at; i < std::min(n, at + (below(2) ? 4 : 8)); ++i) data[i] = (char)(below(8) ? 0xff : 0);
                    break;
                default: {  // a piece from another place
                    size_t length = std::min({(size_t)1 + below(64), n - at});
                    size_t from = below(n - length + 1);
                    data.replace(at, length, sample.data, from, length);
                }
            }
        }
        if (below(12) == 0) data.resize(below(n) + 1);
        fs::path path = work / ("now" + fs::path(sample.name).extension().string());
        std::ofstream(path, std::ios::binary) << data;
        auto begin = Clock::now();
        DQLDocument *document = nullptr;
        if (dql_open(path.c_str(), 1, &document, error, sizeof error) == DQLDone) {
            ++opened;
            size_t count = 0;
            const DQLNode *nodes = dql_nodes(document, &count);
            for (size_t i = 0; i < count && since(begin) < 2; ++i)
                for (int structure = 0; structure <= (nodes[i].structure[0] != 0); ++structure) {
                    const DQLTable *table = nullptr;
                    auto one = Clock::now();
                    if (dql_table(document, i, structure, 100, 50, .5, 0, &table, error, sizeof error) == DQLDone) dql_table_free(table);
                    if (since(one) > 2) {
                        printf("%s: a table took %.1f s\n", sample.name.c_str(), since(one));
                        fs::copy_file(path, work / ("slow-" + std::to_string(files) + "-" + sample.name), fs::copy_options::overwrite_existing);
                        ++slow;
                    }
                }
            dql_close(document);
        }
        longest = std::max(longest, since(begin));
        ++files;
    }
    rusage usage;
    getrusage(RUSAGE_SELF, &usage);
    printf("%d damaged files, %d opened, longest %.1f s, peak memory %ld MB\n", files, opened, longest, usage.ru_maxrss / 1048576);
    return slow > 0;
}
