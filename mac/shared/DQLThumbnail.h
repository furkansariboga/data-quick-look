#import <CoreGraphics/CoreGraphics.h>

#import "DQLFile.h"

NS_ASSUME_NONNULL_BEGIN

// A small picture of the first table in a file.
@interface DQLThumbnail : NSObject
+ (nullable instancetype)thumbnailWithURL:(NSURL *)url error:(NSError **)error;
// Fills the square, whose sides are `points` long on the screen.
- (void)drawInContext:(CGContextRef)context rect:(CGRect)rect points:(CGFloat)points;
@end

NS_ASSUME_NONNULL_END
