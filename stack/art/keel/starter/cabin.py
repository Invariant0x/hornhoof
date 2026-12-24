"""Equipment of the single-seat 01. Deck datum in metres, bow toward +Y."""

import cabin_cryo
import cabin_eva
import cabin_flight
import cabin_stock
import cabin_water


def build(k):
    # Cabin faces and shaded fittings use one set of finishes across the
    # helm, working bay and berth. The pressure hull has a separate palette.
    k.finish("enamel", "53544F", metal=.51, rough=.49, kind="paint")
    k.finish("gunmetal", "4C4F50", metal=.61, rough=.49, kind="paint")
    k.finish("agedCopper", "967451", metal=.79, rough=.41)
    k.finish("phosphor", "F1C277", metal=.02, rough=.48, glow=1.05)
    k.finish("graticule", "84AAA3", metal=.02, rough=.55, glow=.63)
    k.finish("anodised", "777065", metal=.74, rough=.45)
    k.finish("oxblood", "423E38", metal=.01, rough=.69, kind="leather")
    k.finish("welt", "AA9169", metal=.01, rough=.77, kind="leather")
    k.finish("linen", "D2C9B5", metal=.01, rough=.91, kind="fabric")
    k.finish("webbing", "46443C", metal=.01, rough=.86, kind="fabric")
    k.finish("aurum", "C59755", metal=.94, rough=.14)
    k.finish("trauma", "934C38", metal=.02, rough=.79, kind="fabric")
    k.finish("tie", "BA914D", metal=.04, rough=.76, kind="fabric")
    k.finish("pressure", "BDB7A6", metal=.02, rough=.81, kind="fabric")
    cabin_flight.build(k)
    cabin_eva.build(k)
    cabin_cryo.build(k)
    cabin_stock.build(k)
    cabin_water.build(k)
