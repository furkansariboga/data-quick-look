#import <Foundation/Foundation.h>

#import "data_core.h"

NS_ASSUME_NONNULL_BEGIN

// A table that was read. The view stays valid as long as the object.
@interface DQLSheet : NSObject
@property(nonatomic, readonly) const DQLTable *table;
- (NSString *)textAtRow:(NSInteger)row column:(NSInteger)column;
@end

// An open data file. Reading blocks: use it on one background queue.
@interface DQLFile : NSObject
+ (nullable instancetype)fileWithURL:(NSURL *)url maxSeconds:(double)seconds error:(NSError **)error;
@property(nonatomic, readonly) NSString *format;
@property(nonatomic, readonly) const DQLNode *nodes;
@property(nonatomic, readonly) NSInteger nodeCount;
@property(nonatomic, readonly) NSInteger firstNode;
// With `structure`: the columns or attributes instead of the data.
- (nullable DQLSheet *)sheetForNode:(NSInteger)node structure:(BOOL)structure rows:(NSInteger)rows columns:(NSInteger)columns
                         maxSeconds:(double)seconds error:(NSError **)error;
// Ends reading soon. Works from any thread.
- (void)cancel;
@end

NSString *DQLString(const char *text);

NS_ASSUME_NONNULL_END
