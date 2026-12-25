#import "DQLFile.h"

NSString *DQLString(const char *text) {
    return (text ? @(text) : nil) ?: @"";
}

static NSError *makeError(DQLStatus status, const char *message) {
    if (status == DQLCancelled) return [NSError errorWithDomain:NSCocoaErrorDomain code:NSUserCancelledError userInfo:nil];
    return [NSError errorWithDomain:NSCocoaErrorDomain code:NSFileReadCorruptFileError userInfo:@{NSLocalizedDescriptionKey : DQLString(message)}];
}

@interface DQLSheet ()
- (instancetype)initWithTable:(const DQLTable *)table;
@end

@implementation DQLSheet
- (instancetype)initWithTable:(const DQLTable *)table {
    if ((self = [super init])) _table = table;
    return self;
}
- (void)dealloc { dql_table_free(_table); }
- (NSString *)textAtRow:(NSInteger)row column:(NSInteger)column {
    return DQLString(_table->cells[(size_t)row * _table->columnCount + (size_t)column].text);
}
@end

@implementation DQLFile {
    DQLDocument *_document;
    NSURL *_url;
    BOOL _scoped;
}

+ (instancetype)fileWithURL:(NSURL *)url maxSeconds:(double)seconds error:(NSError **)error {
    char message[1024] = "";
    DQLFile *file = [[self alloc] init];
    file->_url = url;
    file->_scoped = [url startAccessingSecurityScopedResource];
    DQLStatus status = dql_open(url.fileSystemRepresentation, seconds, &file->_document, message, sizeof message);
    if (status == DQLDone) {
        size_t count = 0;
        file->_nodes = dql_nodes(file->_document, &count);
        file->_nodeCount = (NSInteger)count;
        return file;
    }
    if (error) *error = makeError(status, message);
    return nil;
}

- (void)dealloc {
    dql_close(_document);
    if (_scoped) [_url stopAccessingSecurityScopedResource];
}

- (NSString *)format { return DQLString(dql_format(_document)); }
- (NSInteger)firstNode { return (NSInteger)dql_first(_document); }
- (void)cancel { dql_cancel(_document); }
- (uint64_t)order { return dql_order(_document); }

- (DQLSheet *)sheetForNode:(NSInteger)node structure:(BOOL)structure rows:(NSInteger)rows columns:(NSInteger)columns
                maxSeconds:(double)seconds order:(uint64_t)order error:(NSError **)error {
    char message[1024] = "";
    const DQLTable *table = nullptr;
    DQLStatus status = dql_table(_document, (size_t)node, structure, (size_t)rows, (size_t)columns, seconds, order, &table, message, sizeof message);
    if (status == DQLDone) return [[DQLSheet alloc] initWithTable:table];
    if (error) *error = makeError(status, message);
    return nil;
}

@end
