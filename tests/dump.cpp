// Prints everything the core reads from a file as JSON, for tests and for a look
// from Terminal: data-dump [--rows N] <file>
#include <cstdio>
#include <cstdlib>
#include <cstring>

#include "data_core.h"

static void text(const char *key, const char *value) {
    printf("\"%s\":\"", key);
    for (const char *c = value; *c; ++c) {
        if (*c == '"' || *c == '\\') printf("\\%c", *c);
        else if ((unsigned char)*c < 32) printf("\\u%04x", *c);
        else putchar(*c);
    }
    putchar('"');
}

int main(int argc, char **argv) {
    size_t rows = 1000;
    if (argc == 4 && !strcmp(argv[1], "--rows")) rows = strtoul(argv[2], nullptr, 10);
    else if (argc != 2) return 64;
    char error[1024];
    DQLDocument *document = nullptr;
    if (dql_open(argv[argc - 1], 10, &document, error, sizeof error) != DQLDone) {
        printf("{");
        text("error", error);
        printf("}\n");
        return 0;
    }
    size_t count = 0;
    const DQLNode *nodes = dql_nodes(document, &count);
    printf("{\"first\":%zu,", dql_first(document));
    text("format", dql_format(document));
    printf(",\"nodes\":[");
    for (size_t i = 0; i < count; ++i) {
        printf("%s{\"depth\":%u,\"kind\":%d,", i ? ",\n" : "\n", nodes[i].depth, nodes[i].kind);
        text("name", nodes[i].name);
        printf(","), text("detail", nodes[i].detail);
        printf(","), text("structure", nodes[i].structure);
        for (int structure = 0; structure <= (nodes[i].structure[0] != 0); ++structure) {
            printf(",\"%s\":{", structure ? "second" : "table");
            const DQLTable *table = nullptr;
            if (dql_table(document, i, structure, rows, 200, 5, 0, &table, error, sizeof error) != DQLDone) {
                text("error", error);
                printf("}");
                continue;
            }
            text("summary", table->summary);
            printf(","), text("notice", table->notice);
            printf(",\"firstRow\":%lld,\"columns\":[", (long long)table->firstRow);
            for (size_t c = 0; c < table->columnCount; ++c) {
                printf("%s{", c ? "," : "");
                text("name", table->columns[c].name);
                printf(","), text("type", table->columns[c].detail);
                printf(",\"numeric\":%s}", table->columns[c].numeric ? "true" : "false");
            }
            printf("],\"rows\":[");
            for (size_t r = 0; r < table->rowCount; ++r) {
                printf("%s[", r ? "," : "");
                for (size_t c = 0; c < table->columnCount; ++c) {
                    const DQLCell &cell = table->cells[r * table->columnCount + c];
                    printf("%s{\"kind\":%d,", c ? "," : "", cell.kind);
                    text("text", cell.text);
                    printf("}");
                }
                printf("]");
            }
            printf("]}");
            dql_table_free(table);
        }
        printf("}");
    }
    printf("]}\n");
    dql_close(document);
}
