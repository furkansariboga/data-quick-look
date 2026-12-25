#import "DQLThumbnail.h"

#import <AppKit/AppKit.h>

@implementation DQLThumbnail {
    DQLSheet *_sheet;
    NSString *_format;
}

+ (instancetype)thumbnailWithURL:(NSURL *)url error:(NSError **)error {
    DQLFile *file = [DQLFile fileWithURL:url maxSeconds:8 error:error];
    if (!file) return nil;
    DQLThumbnail *result = [[self alloc] init];
    result->_format = file.format;
    // A table that can't be read must not take the picture away: try a few more.
    for (NSInteger i = file.firstNode, tries = 0; i < file.nodeCount && tries < 4 && !result->_sheet; ++i, ++tries)
        result->_sheet = [file sheetForNode:i structure:NO rows:12 columns:5 maxSeconds:4 order:file.order error:error];
    return result->_sheet ? result : nil;
}

- (void)drawInContext:(CGContextRef)context rect:(CGRect)rect points:(CGFloat)points {
    [NSGraphicsContext saveGraphicsState];
    NSGraphicsContext.currentContext = [NSGraphicsContext graphicsContextWithCGContext:context flipped:YES];
    CGContextSaveGState(context);
    // Units with y down. Small pictures have fewer and larger cells.
    CGFloat units = points <= 40 ? 84 : points <= 80 ? 110 : points <= 160 ? 170 : 230;
    CGContextTranslateCTM(context, CGRectGetMinX(rect), CGRectGetMaxY(rect));
    CGContextScaleCTM(context, rect.size.width / units, -rect.size.height / units);

    NSRect card = NSInsetRect(NSMakeRect(0, 0, units, units), units * .04, units * .1);
    NSBezierPath *outline = [NSBezierPath bezierPathWithRoundedRect:card xRadius:6 yRadius:6];
    [NSColor.whiteColor setFill];
    [outline fill];
    [outline addClip];

    const DQLTable *table = _sheet.table;
    const CGFloat rowHeight = 15, font = 9.5, headerHeight = 17;
    NSInteger columns = MIN((NSInteger)table->columnCount, MAX(1, (NSInteger)(card.size.width / (points <= 40 ? 38 : 46))));
    NSColor *blue = [NSColor colorWithSRGBRed:.09 green:.38 blue:.91 alpha:1];
    [blue setFill];
    NSRectFill(NSMakeRect(NSMinX(card), NSMinY(card), card.size.width, headerHeight));

    // Columns share the width by the length of their texts.
    CGFloat widths[8] = {0}, sum = 0;
    columns = MIN(columns, 8);
    for (NSInteger c = 0; c < columns; ++c) {
        NSUInteger letters = MAX((NSUInteger)4, MIN((NSUInteger)16, DQLString(table->columns[c].name).length));
        for (size_t r = 0; r < table->rowCount; ++r) letters = MAX(letters, MIN((NSUInteger)16, [_sheet textAtRow:(NSInteger)r column:c].length));
        sum += widths[c] = (CGFloat)letters;
    }
    NSMutableParagraphStyle *style = [[NSMutableParagraphStyle alloc] init];
    style.lineBreakMode = NSLineBreakByClipping;
    CGFloat x = NSMinX(card);
    for (NSInteger c = 0; c < columns; ++c) {
        CGFloat width = card.size.width * widths[c] / sum;
        style.alignment = table->columns[c].numeric ? NSTextAlignmentRight : NSTextAlignmentLeft;
        [DQLString(table->columns[c].name) drawInRect:NSMakeRect(x + 4, NSMinY(card) + 2.5, width - 8, 12) withAttributes:@{
            NSFontAttributeName : [NSFont systemFontOfSize:font weight:NSFontWeightSemibold],
            NSForegroundColorAttributeName : NSColor.whiteColor,
            NSParagraphStyleAttributeName : [style copy]
        }];
        for (NSInteger r = 0; NSMinY(card) + headerHeight + r * rowHeight < NSMaxY(card); ++r) {
            CGFloat y = NSMinY(card) + headerHeight + r * rowHeight;
            if (r % 2 == 1) {
                [[NSColor colorWithSRGBRed:.93 green:.955 blue:1 alpha:1] setFill];
                NSRectFill(NSMakeRect(x, y, width + .5, rowHeight));
            }
            if (r >= (NSInteger)table->rowCount) continue;
            uint8_t kind = table->cells[(size_t)r * table->columnCount + (size_t)c].kind;
            BOOL gray = kind == DQLCellNull || kind == DQLCellBlob;
            style.alignment = kind == DQLCellNumber || (kind == DQLCellNull && table->columns[c].numeric) ? NSTextAlignmentRight : NSTextAlignmentLeft;
            [[_sheet textAtRow:r column:c] drawInRect:NSMakeRect(x + 4, y + 1.5, width - 8, 12) withAttributes:@{
                NSFontAttributeName : [NSFont monospacedDigitSystemFontOfSize:font weight:NSFontWeightRegular],
                NSForegroundColorAttributeName : gray ? [NSColor colorWithSRGBRed:.6 green:.62 blue:.66 alpha:1]
                                                      : [NSColor colorWithSRGBRed:.13 green:.14 blue:.17 alpha:1],
                NSParagraphStyleAttributeName : [style copy]
            }];
        }
        x += width;
        if (c + 1 < columns) {
            [[NSColor colorWithSRGBRed:.8 green:.83 blue:.89 alpha:1] setFill];
            NSRectFill(NSMakeRect(x - .25, NSMinY(card) + headerHeight, .5, card.size.height));
        }
    }

    // The name of the format, in the corner.
    if (points > 40) {
        CGFloat size = units * .085;
        NSDictionary *attributes = @{NSFontAttributeName : [NSFont systemFontOfSize:size weight:NSFontWeightBold], NSForegroundColorAttributeName : NSColor.whiteColor};
        NSSize text = [_format sizeWithAttributes:attributes];
        NSRect label = NSMakeRect(NSMaxX(card) - text.width - size * 1.4, NSMaxY(card) - text.height - size * .9, text.width + size, text.height + size * .4);
        [[NSColor colorWithSRGBRed:.04 green:.22 blue:.62 alpha:1] setFill];
        [[NSBezierPath bezierPathWithRoundedRect:label xRadius:size * .4 yRadius:size * .4] fill];
        [_format drawAtPoint:NSMakePoint(NSMinX(label) + size * .5, NSMinY(label) + size * .2) withAttributes:attributes];
    }
    [[NSColor colorWithSRGBRed:.62 green:.67 blue:.77 alpha:1] setStroke];
    outline.lineWidth = 1.2;
    [outline stroke];
    CGContextRestoreGState(context);
    [NSGraphicsContext restoreGraphicsState];
}

@end
