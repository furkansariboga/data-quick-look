#import <Cocoa/Cocoa.h>

NS_ASSUME_NONNULL_BEGIN

// Shows a data file: the list of its tables, and the rows of one of them.
@interface DQLViewerView : NSView

// Reads in the background and shows a spinner, or a message if it fails.
// `completion` runs on the main thread when the first table is visible, and not
// at all after a newer load.
- (void)loadURL:(NSURL *)url completion:(nullable void (^)(NSError *_Nullable error))completion;
- (void)cancel;
// Loads again what `cancel` stopped, if anything.
- (void)resume;

// For tests.
@property(nonatomic, readonly) NSOutlineView *sidebar;
@property(nonatomic, readonly) NSTableView *grid;
@property(nonatomic, readonly) NSSegmentedControl *views;
@property(nonatomic, readonly) NSString *summary;
@property(nonatomic, readonly) NSString *notice;
@property(nonatomic, readonly) NSString *message;
@property(nonatomic, readonly) BOOL busy;

@end

NS_ASSUME_NONNULL_END
