cmake_minimum_required(VERSION 3.24)
project(TaomniCefSurface LANGUAGES C CXX)

if(NOT IS_ABSOLUTE "${CEF_ROOT}" OR NOT CMAKE_BUILD_TYPE STREQUAL "Release")
  message(FATAL_ERROR "Use the verified CEF 158 minimal SDK and Release")
endif()
if(APPLE)
  enable_language(OBJCXX)
  # The CEF sandbox wrapper includes .mm files. CXX features alone leave
  # them in the compiler's default dialect on older Command Line Tools.
  set(CMAKE_OBJCXX_STANDARD 20)
  set(CMAKE_OBJCXX_STANDARD_REQUIRED ON)
  if(NOT CMAKE_OSX_ARCHITECTURES MATCHES "^(arm64|x86_64)$")
    message(FATAL_ERROR "Build one explicit native macOS architecture per SDK")
  endif()
elseif(NOT CMAKE_SYSTEM_NAME STREQUAL "Linux" OR NOT CMAKE_SYSTEM_PROCESSOR STREQUAL "x86_64")
  message(FATAL_ERROR "Use the separate Windows bootstrap project on Windows")
endif()

list(APPEND CMAKE_MODULE_PATH "${CEF_ROOT}/cmake")
set(api_version 15800)
find_package(CEF REQUIRED)
if(NOT USE_SANDBOX)
  message(FATAL_ERROR "Sandbox support is mandatory")
endif()
add_subdirectory("${CEF_LIBCEF_DLL_WRAPPER_PATH}" wrapper)
set(CEF_TARGET taomni_cef_qa)
SET_CEF_TARGET_OUT_DIR()
if(APPLE)
  set(CEF_APP "${CEF_TARGET_OUT_DIR}/${CEF_TARGET}.app")
  add_executable(${CEF_TARGET} MACOSX_BUNDLE mac_main.mm posix_app.cc)
  SET_EXECUTABLE_TARGET_PROPERTIES(${CEF_TARGET})
  target_link_libraries(${CEF_TARGET} libcef_dll_wrapper ${CEF_STANDARD_LIBS})
  set_target_properties(${CEF_TARGET} PROPERTIES
    MACOSX_BUNDLE_GUI_IDENTIFIER "com.taomni.app.qa.cefsurface"
    MACOSX_BUNDLE_BUNDLE_NAME "${CEF_TARGET}"
    RUNTIME_OUTPUT_DIRECTORY "${CEF_TARGET_OUT_DIR}")
  # The SDK uses ln -sf for directory aliases. On a relink BSD ln follows
  # existing aliases and writes broken links inside Versions/A. Recreate
  # just the generated framework before the SDK copies the pinned bytes.
  add_custom_command(TARGET ${CEF_TARGET} PRE_LINK
    COMMAND "${CMAKE_COMMAND}" -E rm -rf
      "$<TARGET_BUNDLE_DIR:${CEF_TARGET}>/Contents/Frameworks/Chromium Embedded Framework.framework"
    VERBATIM)
  COPY_MAC_FRAMEWORK("${CEF_TARGET}" "${CEF_BINARY_DIR}" "${CEF_APP}")
  foreach(row IN LISTS CEF_HELPER_APP_SUFFIXES)
    string(REPLACE ":" ";" parts "${row}")
    list(GET parts 0 suffix)
    list(GET parts 1 target_suffix)
    list(GET parts 2 id_suffix)
    set(helper "surface_helper${target_suffix}")
    set(name "${CEF_TARGET} Helper${suffix}")
    add_executable(${helper} MACOSX_BUNDLE mac_helper.cc)
    SET_EXECUTABLE_TARGET_PROPERTIES(${helper})
    target_link_libraries(${helper} libcef_dll_wrapper ${CEF_STANDARD_LIBS})
    set_target_properties(${helper} PROPERTIES OUTPUT_NAME "${name}"
      RUNTIME_OUTPUT_DIRECTORY "${CEF_TARGET_OUT_DIR}"
      MACOSX_BUNDLE_INFO_PLIST "${CMAKE_CURRENT_SOURCE_DIR}/helper.plist.in"
      MACOSX_BUNDLE_GUI_IDENTIFIER "com.taomni.app.qa.cefsurface.helper${id_suffix}")
    add_dependencies(${CEF_TARGET} ${helper})
    add_custom_command(TARGET ${CEF_TARGET} POST_BUILD
      COMMAND "${CMAKE_COMMAND}" -E copy_directory
      "$<TARGET_BUNDLE_DIR:${helper}>" "${CEF_APP}/Contents/Frameworks/${name}.app"
      VERBATIM)
  endforeach()
else()
  ADD_LOGICAL_TARGET("libcef_lib" "${CEF_LIB_DEBUG}" "${CEF_LIB_RELEASE}")
  add_executable(${CEF_TARGET} linux_main.cc posix_app.cc)
  SET_EXECUTABLE_TARGET_PROPERTIES(${CEF_TARGET})
  # Reuse the fail-closed Linux namespace and service guards.
  target_compile_options(${CEF_TARGET} PRIVATE -fexceptions)
  target_link_libraries(${CEF_TARGET} libcef_lib libcef_dll_wrapper ${CEF_STANDARD_LIBS}
                        "-Wl,--no-as-needed" EGL GL "-Wl,--as-needed")
  set_target_properties(${CEF_TARGET} PROPERTIES INSTALL_RPATH "$ORIGIN" BUILD_WITH_INSTALL_RPATH TRUE)
endif()
target_compile_features(${CEF_TARGET} PRIVATE cxx_std_20)
if(TAO_CPU_BLANK)
  if(NOT TAO_BLANK_ONLY OR (APPLE AND NOT CMAKE_OSX_ARCHITECTURES STREQUAL "x86_64"))
    message(FATAL_ERROR "CPU comparison requires the x64 blank probe")
  endif()
  target_compile_definitions(${CEF_TARGET} PRIVATE TAO_CPU_BLANK=1)
endif()
if(TAO_BLANK_ONLY)
  target_compile_definitions(${CEF_TARGET} PRIVATE TAO_BLANK_ONLY=1)
  if(NOT APPLE)
    add_executable(taomni_cef_host_qa ../linux/host.cc)
    target_compile_features(taomni_cef_host_qa PRIVATE cxx_std_20)
  endif()
endif()
if(TAO_CHECK_ENGINE_LINK)
  include(engine_link.cmake)
endif()
add_executable(surface_commands command_test.cc)
target_compile_features(surface_commands PRIVATE cxx_std_20)
enable_testing()
add_test(NAME surface_commands COMMAND surface_commands)
