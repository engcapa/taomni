const workday = `<WorkingTimes>
  <WorkingTime><FromTime>08:00:00</FromTime><ToTime>12:00:00</ToTime></WorkingTime>
  <WorkingTime><FromTime>13:00:00</FromTime><ToTime>17:00:00</ToTime></WorkingTime>
</WorkingTimes>`;

const week = Array.from({ length: 7 }, (_, index) => {
  const working = index > 0 && index < 6;
  return `<WeekDay><DayType>${index + 1}</DayType><DayWorking>${Number(working)}</DayWorking>${working ? workday : ""}</WeekDay>`;
}).join("\n");

export function createDocument(extension) {
  if (extension !== "mppx") throw new Error("Expected an MSPDI project.");
  const today = new Date();
  const date = [today.getFullYear(), String(today.getMonth() + 1).padStart(2, "0"),
    String(today.getDate()).padStart(2, "0")].join("-");
  return new TextEncoder().encode(`<?xml version="1.0" encoding="UTF-8"?>
<Project xmlns="http://schemas.microsoft.com/project">
  <ScheduleFromStart>1</ScheduleFromStart>
  <StartDate>${date}T08:00:00</StartDate>
  <CalendarUID>1</CalendarUID>
  <DefaultStartTime>08:00:00</DefaultStartTime>
  <DefaultFinishTime>17:00:00</DefaultFinishTime>
  <MinutesPerDay>480</MinutesPerDay>
  <MinutesPerWeek>2400</MinutesPerWeek>
  <DaysPerMonth>20</DaysPerMonth>
  <Calendars><Calendar>
    <UID>1</UID><Name>Standard</Name><IsBaseCalendar>1</IsBaseCalendar><BaseCalendarUID>-1</BaseCalendarUID>
    <WeekDays>${week}</WeekDays>
  </Calendar></Calendars>
  <Tasks></Tasks>
</Project>`);
}
