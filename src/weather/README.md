# Weather on a slide

Open **Edit** and add **Weather** alongside the other live slide items. The item is blank on the audience output until it has a forecast. An imported show never contacts a weather service on its own.

## Use a local forecast

1. Choose **Embed JSON** on the item. Pick an ordinary local `.json` file in MET Norway’s [Locationforecast format](https://api.met.no/weatherapi/locationforecast/2.0/documentation).
2. Choose **°C** or **°F** and switch between **Hourly** and **Daily**. Use **−** and **+** to adjust the size. The temperature and wind labels fit the item’s box.
3. Check the MET Norway update time in the preview. Present the slide again to replace a frozen live cue.

Coordinates are optional for a local file. When the item and the forecast both provide coordinates, they must agree within 0.05 degrees. Imports accept up to 2 MiB and 384 time points in increasing order, with temperature in Celsius and wind speed in metres per second. Missing wind is shown as a dash.

The slide stores a compact forecast under `weather.gpuiForecast`. It contains the update time, forecast times, temperatures, wind speeds and weather symbols. It omits the file path, source geometry and unrelated metadata. **Clear forecast** removes this snapshot. The operator can undo edits.

## Request a new forecast

1. Enter latitude and longitude, separated by a comma. Optionally append altitude in whole metres. Press **Set location** on the target item. **Load** copies an existing location into the field. A change of location clears the old forecast.
2. Press **Review refresh** and verify the coordinates displayed for that item. **Cancel** leaves the network untouched.
3. Press **Send & save** to request a forecast for that location and embed it in the show. The only network destination is `https://api.met.no/weatherapi/locationforecast/2.0/complete`. The request contains latitude, longitude and optional altitude. It uses the application's user agent and the system TLS trust store. No automatic refresh, redirects, credential forwarding or location detection are used.

Coordinates entered or imported on an item travel with the show. Sending a request exposes that location and the client IP address to MET Norway. A recent response for the same rounded coordinates and altitude is reused for up to one hour. The session cache holds up to eight places. The editor discards a pending result if the target show or slide has changed.

## Reading the cards

The first card shows the nearest reading. Hourly mode then targets four, seven and twelve hours from the start of the current hour. Daily mode targets local noon on each of the next three dates. Times are converted from the provider's timestamps to the operator computer's local time. Unavailable slots are skipped. When the nearest reading is more than three hours away, the cards show the saved period using times or dates in place of relative labels. The update timestamp remains visible.

The native renderer draws its own weather symbols. Other FreeShow clients can read the original item settings and may use their own weather service. The saved snapshot is a GPUI extension. See [MET Norway licensing and attribution](https://api.met.no/doc/License) when redistributing forecasts.

## Tests

`cargo test weather::` uses synthetic MET data, bounded mock HTTP responses, clock changes and local files. The isolated desktop scenario checks review, cancellation, a cache hit and presentation. The X11 script `scripts/weather.py` captures four audience frames and checks temperatures, symbol placement, source credit and an empty offline item. None require a live location or network access.
